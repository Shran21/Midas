# $id, $version and $scope are set above. Package agreements are never accepted here, and a
# mismatching installer hash is never ignored.
try {
    Import-Module Microsoft.WinGet.Client
    $result = Update-WinGetPackage -Id $id -MatchOption EqualsCaseInsensitive -Version $version `
        -Source winget -Scope $scope -Mode Silent -Confirm:$false
    if (-not $result) {
        Reply @{ status = 'NoApplicableUpgrade' }
        exit 0
    }
    $code = 0
    if ($result.ExtendedErrorCode) { $code = $result.ExtendedErrorCode.HResult }
    # The installer's own code says more, where there is one.
    if ($result.InstallerErrorCode) {
        $code = [BitConverter]::ToInt32([BitConverter]::GetBytes([uint32]$result.InstallerErrorCode), 0)
    }
    Reply @{ status = [string]$result.Status; restart = [bool]$result.RebootRequired; code = $code }
} catch {
    for ($e = $_.Exception; $e; $e = $e.InnerException) {
        $type = $e.GetType().Name
        if ($type -eq 'NoPackageFoundException') {
            Reply @{ status = 'NoApplicableUpgrade' }
            exit 0
        }
        if ($type -like 'PackageAgreements*') {
            Reply @{ status = 'PackageAgreementsNotAccepted' }
            exit 0
        }
    }
    Reply @{ status = 'Failed'; code = $_.Exception.HResult }
}
