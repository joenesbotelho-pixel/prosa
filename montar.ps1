# Compila o Prosa e monta a pasta pronta para usar em dist\Prosa.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$obs = 'runtime\obs'
if (!(Test-Path "$obs\bin\64bit\obs.dll")) {
    # OBS oficial, na versao que as bindings esperam, conferido pelo SHA-256.
    $zip = 'runtime\obs.zip'
    New-Item -ItemType Directory -Force $obs | Out-Null
    curl.exe -fL -o $zip 'https://github.com/obsproject/obs-studio/releases/download/32.1.0/OBS-Studio-32.1.0-Windows-x64.zip'
    if ((Get-FileHash $zip).Hash -ne '7C742F250DC1355CA4A7CCFBCD07A1B63F53EA46F4E052BCE2426D8D324EE90D') { throw 'O arquivo do OBS nao confere.' }
    Expand-Archive $zip $obs -Force
    Remove-Item $zip
    curl.exe -fL -o "$obs\COPYING.txt" 'https://raw.githubusercontent.com/obsproject/obs-studio/32.1.0/COPYING'
}
# O antivirus as vezes segura um arquivo recem-criado; nesse caso, basta repetir.
foreach ($i in 1..4) { cargo build --release; if (!$LASTEXITCODE) { break } }
if ($LASTEXITCODE) { throw 'A compilacao falhou.' }
$rel = if ($env:CARGO_TARGET_DIR) { "$env:CARGO_TARGET_DIR\release" } else { 'target\release' }
$out = 'dist\Prosa'
New-Item -ItemType Directory -Force "$out\obs\bin\64bit", "$out\obs\obs-plugins\64bit", "$out\obs\data\obs-plugins" | Out-Null
Copy-Item "$rel\prosa.exe" "$out\Prosa.exe"
Copy-Item "$rel\prosa-decoder.exe", 'LICENSE' $out
Copy-Item "$rel\prosa-obs.exe" "$out\obs\bin\64bit"
# So o que a captura usa; ficam de fora a interface do OBS, o navegador e os simbolos.
$bin = 'obs.dll', 'libobs-d3d11.dll', 'libobs-winrt.dll', 'w32-pthreads.dll', 'zlib.dll', 'libx264-164.dll', 'librist.dll', 'srt.dll', 'libcurl.dll', 'datachannel.dll', 'av*.dll', 'sw*.dll', 'obs-amf-test.exe', 'obs-nvenc-test.exe', 'obs-qsv-test.exe', 'obs-ffmpeg-mux.exe'
foreach ($f in $bin) { Copy-Item "$obs\bin\64bit\$f" "$out\obs\bin\64bit" }
foreach ($m in 'win-capture', 'win-wasapi', 'win-dshow', 'obs-ffmpeg', 'obs-nvenc', 'obs-qsv11', 'obs-x264') {
    Copy-Item "$obs\obs-plugins\64bit\$m.dll" "$out\obs\obs-plugins\64bit"
    if (Test-Path "$obs\data\obs-plugins\$m") { Copy-Item "$obs\data\obs-plugins\$m" "$out\obs\data\obs-plugins" -Recurse -Force }
}
Copy-Item "$obs\data\libobs" "$out\obs\data" -Recurse -Force
Copy-Item "$obs\COPYING.txt" "$out\obs"
# DLLs do Visual C++ que o OBS usa; os nossos programas ja as levam embutidas.
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -products * -latest -property installationPath
$crt = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" -Directory | Select-Object -Last 1
if (!$crt) { throw 'Nao achei as DLLs do Visual C++.' }
foreach ($f in 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll') { Copy-Item "$($crt.FullName)\$f" "$out\obs\bin\64bit" }
New-Item -ItemType Directory -Force "$out\licencas" | Out-Null
Copy-Item 'app\assets\*.txt' "$out\licencas"
Write-Host "Pronto: $out\Prosa.exe"

# Instalador
$nsis = 'runtime\nsis-3.13\makensis.exe'
if (!(Test-Path $nsis)) {
    $zip = 'runtime\nsis.zip'
    curl.exe -fL -o $zip 'https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip'
    if ((Get-FileHash $zip -Algorithm SHA1).Hash -ne 'DB14F8AF2EA346B786C6AE19343F61AAF5E09B8E') { throw 'O arquivo do NSIS nao confere.' }
    Expand-Archive $zip 'runtime' -Force
    Remove-Item $zip
}
$v = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$setup = "$PSScriptRoot\dist\Instalar-Prosa-$v.exe"
& $nsis /V2 /INPUTCHARSET UTF8 "/DVERSAO=$v" "/DSAIDA=$setup" instalador.nsi
if ($LASTEXITCODE) { throw 'O instalador falhou.' }
Write-Host "Pronto: $setup"
