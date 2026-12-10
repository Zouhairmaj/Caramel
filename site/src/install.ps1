# Caramel installer for Windows: irm https://caramel.video/install | iex
#
# The Windows version of Caramel is not published yet. Until it is, this script
# only says so. It never calls `exit`, which would close the visitor's PowerShell.
#
# Source: https://github.com/Zouhairmaj/caramel/blob/alpha/site/src/install.ps1
& {
    Write-Host ''
    Write-Host 'Caramel for Windows is coming soon.' -ForegroundColor Yellow
    Write-Host 'This same line will install it as soon as it is published:'
    Write-Host '  https://github.com/Zouhairmaj/caramel/releases'
    Write-Host ''
    Write-Host 'Synology NAS: add the package source https://caramel.video/synology in Package Center.'
    Write-Host 'Mac: curl -fsSL https://caramel.video/install | sh'
    Write-Host ''
}
