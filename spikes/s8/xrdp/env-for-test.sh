# Source me: random throwaway credentials for the local container, kept only in this shell.
export XRDP_USER=rdptest
export XRDP_PASSWORD="t$(openssl rand -hex 8)"
export S8_HOST=127.0.0.1 S8_PORT=13489 S8_USER="$XRDP_USER" S8_PASSWORD="$XRDP_PASSWORD"
