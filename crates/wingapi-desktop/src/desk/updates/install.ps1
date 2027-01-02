$ErrorActionPreference = 'Stop'
$stage = $PWD.Path
$target = $env:WINGAPI_TARGET
if ((Split-Path -Leaf $stage) -notlike '.wingapi-update-*' -or !(Test-Path -LiteralPath $target -PathType Container)) { exit 1 }
Wait-Process -Id $env:WINGAPI_PARENT -ErrorAction SilentlyContinue
try {
    if (Test-Path -LiteralPath 'setup.exe') {
        Start-Process -FilePath "$stage\setup.exe" -ArgumentList '/SILENT', '/NORESTART', ('/DIR="' + $target + '"') -Verb RunAs -Wait
    } else {
        $previous = New-Item -ItemType Directory -Path 'previous'
        try {
            foreach ($name in 'wingapi.exe', 'wingapi-desktop.exe', 'Licenses') {
                $destination = Join-Path $target $name
                if (Test-Path -LiteralPath $destination) {
                    Move-Item -LiteralPath $destination -Destination $previous.FullName
                }
                Move-Item -LiteralPath "WingApi\$name" -Destination $target
            }
        } catch {
            foreach ($old in Get-ChildItem -LiteralPath 'previous') {
                $destination = Join-Path $target $old.Name
                if (Test-Path -LiteralPath $destination) {
                    Move-Item -LiteralPath $destination -Destination 'WingApi'
                }
                Move-Item -LiteralPath $old.FullName -Destination $target
            }
        }
    }
} finally {
    Set-Location -LiteralPath $target
    Start-Process -FilePath "$target\wingapi-desktop.exe"
}
Remove-Item -LiteralPath $stage -Recurse -Force
