# Adds or removes one folder in the user's PATH. Used by the FerroLink setup.
# The value is read and written without expanding %VARIABLES% and keeps its registry type.
# NSIS itself is not used for this: it would cut a long PATH off.
param(
    [Parameter(Mandatory)][ValidateSet('add', 'remove')][string]$Action,
    [Parameter(Mandatory)][string]$Folder
)

$ErrorActionPreference = 'Stop'
$key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey('Environment')
try {
    $old = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    $kind = if ($key.GetValueNames() -contains 'Path') { $key.GetValueKind('Path') } else { 'ExpandString' }
    $wanted = $Folder.TrimEnd('\')
    $parts = @($old -split ';' | Where-Object { $_ -ne '' -and $_.TrimEnd('\') -ne $wanted })
    if ($Action -eq 'add') { $parts += $wanted }
    $key.SetValue('Path', ($parts -join ';'), $kind)
}
finally {
    $key.Close()
}
