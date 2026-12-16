//! The rest of the connection after TLS: CredSSP and the connector's steps.
//!
//! This follows `ironrdp_tokio::connect_finalize` with one difference. Some Windows servers send
//! a Save Session Info PDU before Server Demand Active (seen when a user's session already
//! exists). IronRDP 0.12 rejects it, so it is skipped here, at the first connect and after a
//! Deactivate All.

use ironrdp_connector::connection_activation::{
    ConnectionActivationSequence, ConnectionActivationState,
};
use ironrdp_connector::credssp::CredsspSequence;
use ironrdp_connector::{
    general_err, ClientConnector, ClientConnectorState, ConnectionOutcome, ConnectorResult,
    MultitransportResult, Sequence, ServerName, Written,
};
use ironrdp_core::WriteBuf;
use ironrdp_pdu::rdp::headers::{ShareControlPdu, ShareDataHeader, ShareDataPdu};
use ironrdp_pdu::rdp::multitransport::MultitransportResponsePdu;
use ironrdp_tokio::{
    single_sequence_step, single_sequence_step_read, Framed, FramedRead, FramedWrite, NetworkClient,
};

/// Whether the frame is a Save Session Info PDU.
fn is_save_session_info(frame: &[u8]) -> bool {
    let Ok(data) = ironrdp_pdu::mcs::decode_send_data_indication(frame) else {
        return false;
    };
    let Ok(share) = ironrdp_pdu::rdp::headers::decode_share_control(data) else {
        return false;
    };
    matches!(
        share.pdu,
        ShareControlPdu::Data(ShareDataHeader {
            share_data_pdu: ShareDataPdu::SaveSessionInfo(_),
            ..
        })
    )
}

/// Reads the next frame for a sequence that is waiting for Demand Active, without the Save
/// Session Info PDUs in front of it.
async fn read_demand_active<S: FramedRead>(
    framed: &mut Framed<S>,
    sequence: &dyn Sequence,
) -> ConnectorResult<Vec<u8>> {
    loop {
        let hint = sequence
            .next_pdu_hint()
            .ok_or_else(|| general_err!("no PDU expected during capabilities exchange"))?;
        let frame = framed
            .read_by_hint(hint)
            .await
            .map_err(|e| ironrdp_connector::custom_err!("read frame by hint", e))?;
        if !is_save_session_info(&frame) {
            return Ok(frame.to_vec());
        }
        tracing::debug!("save session info before demand active: skipped");
    }
}

/// One read step of the Deactivation-Reactivation sequence.
pub(crate) async fn activation_step<S: FramedRead>(
    framed: &mut Framed<S>,
    sequence: &mut ConnectionActivationSequence,
    buf: &mut WriteBuf,
) -> ConnectorResult<Written> {
    if matches!(
        sequence.connection_activation_state(),
        ConnectionActivationState::CapabilitiesExchange
    ) {
        let frame = read_demand_active(framed, sequence).await?;
        buf.clear();
        sequence.step(&frame, framed.last_read_at(), buf)
    } else {
        single_sequence_step_read(framed, sequence, buf).await
    }
}

/// CredSSP (when negotiated) and every connector step up to the result.
pub(crate) async fn connect_finalize<S, N>(
    mut connector: ClientConnector,
    framed: &mut Framed<S>,
    network_client: &mut N,
    server_name: ServerName,
    server_public_key: Vec<u8>,
) -> ConnectorResult<ConnectionOutcome>
where
    S: FramedRead + FramedWrite,
    N: NetworkClient,
{
    let mut buf = WriteBuf::new();

    if connector.should_perform_credssp() {
        let ClientConnectorState::Credssp {
            selected_protocol, ..
        } = connector.state
        else {
            return Err(general_err!("invalid connector state for CredSSP sequence"));
        };
        let (sequence, request) = CredsspSequence::init(
            connector.config.credentials.clone(),
            connector.config.domain.as_deref(),
            selected_protocol,
            server_name,
            server_public_key,
            None,
        )?;
        ironrdp_tokio::perform_credssp(framed, network_client, &mut buf, sequence, request).await?;
        connector.mark_credssp_as_done();
    }

    loop {
        if connector.should_perform_multitransport() {
            // UDP transport is not supported: say so and go on over TCP.
            ironrdp_tokio::complete_multitransport(
                &mut connector,
                framed,
                MultitransportResult::Failure(MultitransportResponsePdu::E_ABORT),
            )
            .await?;
            continue;
        }

        if matches!(
            connector.state,
            ClientConnectorState::CapabilitiesExchange { .. }
        ) {
            let frame = read_demand_active(framed, &connector).await?;
            buf.clear();
            let written = connector.step(&frame, framed.last_read_at(), &mut buf)?;
            if written.size().is_some() {
                framed
                    .write_all(buf.filled())
                    .await
                    .map_err(|e| ironrdp_connector::custom_err!("write all", e))?;
            }
        } else {
            single_sequence_step(framed, &mut connector, &mut buf).await?;
        }

        if let Some(outcome) = connector.state.take_outcome() {
            return Ok(outcome);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::borrow::Cow;

    use ironrdp_core::encode_vec;
    use ironrdp_pdu::mcs::SendDataIndication;
    use ironrdp_pdu::rdp::client_info::CompressionType;
    use ironrdp_pdu::rdp::headers::{CompressionFlags, ShareControlHeader, StreamPriority};
    use ironrdp_pdu::rdp::session_info::{InfoData, InfoType, SaveSessionInfoPdu};
    use ironrdp_pdu::x224::X224;

    use super::*;

    fn frame(share_data_pdu: ShareDataPdu) -> Vec<u8> {
        let share = ShareControlHeader {
            share_control_pdu: ShareControlPdu::Data(ShareDataHeader {
                share_data_pdu,
                stream_priority: StreamPriority::Medium,
                compression_flags: CompressionFlags::empty(),
                compression_type: CompressionType::K8,
            }),
            pdu_source: 1002,
            share_id: 0x0001_03ea,
        };
        encode_vec(&X224(SendDataIndication {
            initiator_id: 1002,
            channel_id: 1003,
            user_data: Cow::Owned(encode_vec(&share).expect("share control")),
        }))
        .expect("frame")
    }

    #[test]
    fn only_save_session_info_is_skipped() {
        let info = ShareDataPdu::SaveSessionInfo(SaveSessionInfoPdu {
            info_type: InfoType::PlainNotify,
            info_data: InfoData::PlainNotify,
        });
        assert!(is_save_session_info(&frame(info)));
        let other = ShareDataPdu::ShutdownDenied;
        assert!(!is_save_session_info(&frame(other)));
        assert!(!is_save_session_info(&[3, 0, 0, 4]));
    }
}
