$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
function Reply($answer) {
    [Console]::Out.WriteLine('MIDAS-APPLICATIONS:' + (ConvertTo-Json -InputObject $answer -Compress -Depth 4))
}
# The first integrity, support or other error in the chain of an error record.
function Reason($record) {
    for ($e = $record.Exception; $e; $e = $e.InnerException) {
        $type = $e.GetType().Name
        if ($type -eq 'WindowsPowerShellNotSupported') { return @{ access = 'no_powershell7' } }
        if ($type -eq 'WinGetIntegrityException') {
            $category = [string]$e.Category
            if ($category -like 'AppInstallerNot*' -or $category -eq 'WinGetSourceNotInstalled') {
                return @{ access = 'no_winget' }
            }
            if ($category -eq 'OsNotSupported') { return @{ access = 'unsupported_windows' } }
        }
        # Blocked by group policy, for the whole of WinGet or for this operation.
        if ($e.HResult -eq -1978335174 -or $e.HResult -eq -1978334961) { return @{ access = 'policy' } }
    }
    return @{ access = 'failed'; code = $record.Exception.HResult }
}
if (-not (Get-Module -ListAvailable -Name Microsoft.WinGet.Client)) {
    Reply @{ access = 'no_module' }
    exit 0
}
try {
    Import-Module Microsoft.WinGet.Client
    $rows = @(Get-WinGetPackage -Source winget | Where-Object { $_.IsUpdateAvailable } | ForEach-Object {
        @{
            id = [string]$_.Id
            name = [string]$_.Name
            installed = [string]$_.InstalledVersion
            available = [string](@($_.AvailableVersions)[0])
        }
    })
    Reply @{ access = 'available'; applications = $rows }
} catch {
    Reply (Reason $_)
}
