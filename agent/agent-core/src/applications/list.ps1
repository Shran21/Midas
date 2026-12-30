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
