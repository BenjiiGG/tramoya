# Instala el paquete en una carpeta de prueba, comprueba que funciona y lo quita.
#   powershell -ExecutionPolicy Bypass -File packaging\windows\verify.ps1 -Dir C:\ruta\nueva
param([Parameter(Mandatory)][string]$Dir)
$ErrorActionPreference = "Stop"
function Assert($Condition, $What) { if ($Condition) { "bien: $What" } else { throw "MAL: $What" } }

if (Test-Path $Dir) { throw "$Dir ya existe: indica una carpeta nueva." }
$installer = Get-ChildItem "$PSScriptRoot\..\..\dist\Tramoya-*-windows-x64.exe" | Sort-Object LastWriteTime | Select-Object -Last 1
Assert $installer "hay instalador: $($installer.Name)"

# NSIS exige /D= al final y sin comillas.
$run = Start-Process $installer.FullName -ArgumentList "/S /D=$Dir" -Wait -PassThru
Assert ($run.ExitCode -eq 0) "instala en silencio (código $($run.ExitCode))"
$version = & "$Dir\bin\64bit\tramoya-mcp.exe" --version
Assert ($version -like "tramoya-mcp *") "el servidor MCP arranca: $version"
$legal = "LICENSE.txt", "NOTICE.txt", "THIRD-PARTY.txt", "OBS-Studio-GPL-2.0.txt", "CEF-BSD.txt", "Chromium-credits.html"
Assert (-not ($legal | Where-Object { -not (Test-Path "$Dir\$_") })) "lleva las licencias"
Assert (Test-Path "$Dir\core\obs-browser\obs-browser-page.exe") "lleva el navegador"
Assert (Test-Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Tramoya") "aparece en Aplicaciones instaladas"
Assert (Test-Path "$([Environment]::GetFolderPath('Programs'))\Tramoya.lnk") "está en el menú Inicio"

# Un archivo ajeno tiene que sobrevivir a la actualización y a la desinstalación.
Set-Content "$Dir\ajeno.txt" "no es de Tramoya"
$again = Start-Process $installer.FullName -ArgumentList "/S /D=$Dir" -Wait -PassThru
Assert ($again.ExitCode -eq 0) "se reinstala encima"

# Con el servidor MCP en marcha no se puede actualizar a medias.
$info = New-Object Diagnostics.ProcessStartInfo "$Dir\bin\64bit\tramoya-mcp.exe"
$info.UseShellExecute = $false; $info.RedirectStandardInput = $true; $info.RedirectStandardOutput = $true; $info.RedirectStandardError = $true
$server = [Diagnostics.Process]::Start($info)
$busy = Start-Process $installer.FullName -ArgumentList "/S /D=$Dir" -Wait -PassThru
Assert ($busy.ExitCode -eq 3) "se niega si está en uso (código $($busy.ExitCode))"
$server.StandardInput.Close(); [void]$server.WaitForExit(5000)

# Como lo hace Windows: el desinstalador sigue desde una copia temporal, para poder borrarse, y no se puede esperar por él.
Start-Process "$Dir\Desinstalar.exe" -ArgumentList "/S" -Wait
$limit = (Get-Date).AddSeconds(30)
do {
    Start-Sleep -Milliseconds 300
    $left = @(Get-ChildItem $Dir -Recurse | Select-Object -ExpandProperty Name) -join ","
} while ($left -ne "ajeno.txt" -and (Get-Date) -lt $limit)
Assert ($left -eq "ajeno.txt") "se desinstala y solo queda lo que no era suyo: $left"
Start-Sleep -Milliseconds 500
Assert (-not (Test-Path "$([Environment]::GetFolderPath('Programs'))\Tramoya.lnk")) "sale del menú Inicio"
Assert (-not (Test-Path "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Tramoya")) "sale de Aplicaciones instaladas"
"Todo correcto. Puedes borrar $Dir."
