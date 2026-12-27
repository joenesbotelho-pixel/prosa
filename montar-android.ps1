# Compila o Prosa para Android e deixa o APK em dist.
# Precisa do Rust e do Android Studio (SDK e Java), alem do cmake e do ninja.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$sdk = if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "$env:LOCALAPPDATA\Android\Sdk" }
$ndk = "$sdk\ndk\30.0.16248370"
if (!(Test-Path "$ndk\source.properties")) {
    # NDK oficial (cerca de 700 MB), conferido pelo SHA-1 que o Google publica.
    $zip = 'runtime\ndk.zip'
    New-Item -ItemType Directory -Force 'runtime', "$sdk\ndk" | Out-Null
    curl.exe -fL -o $zip 'https://dl.google.com/android/repository/android-ndk-r30-windows.zip'
    if ((Get-FileHash $zip -Algorithm SHA1).Hash -ne '9BF167A1985FA7D4A036186B78F702EAB9179408') { throw 'O arquivo do NDK nao confere.' }
    & "$env:SystemRoot\System32\tar.exe" -xf $zip -C "$sdk\ndk"
    Move-Item "$sdk\ndk\android-ndk-r30" $ndk
    Remove-Item $zip
}

# Parte em Rust: celulares (arm64) e emulador (x86_64).
$bin = "$ndk\toolchains\llvm\prebuilt\windows-x86_64\bin"
$env:ANDROID_NDK_HOME = $ndk
$env:ANDROID_PLATFORM = 'android-28'
rustup target add aarch64-linux-android x86_64-linux-android
$rel = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
foreach ($p in @(@('aarch64-linux-android', 'arm64-v8a'), @('x86_64-linux-android', 'x86_64'))) {
    $t, $abi = $p
    $u = $t.Replace('-', '_')
    Set-Item "env:CC_$u" "$bin\$($t)28-clang.cmd"
    Set-Item "env:AR_$u" "$bin\llvm-ar.exe"
    Set-Item "env:CARGO_TARGET_$($u.ToUpper())_LINKER" "$bin\$($t)28-clang.cmd"
    cargo build --release -p prosa-android --target $t
    if ($LASTEXITCODE) { throw 'A compilacao em Rust falhou.' }
    New-Item -ItemType Directory -Force "android\app\src\main\jniLibs\$abi" | Out-Null
    Copy-Item "$rel\$t\release\libprosa_android.so" "android\app\src\main\jniLibs\$abi"
}

# O Android so aceita atualizar um app assinado com a mesma chave da versao anterior.
if (!$env:JAVA_HOME) { $env:JAVA_HOME = "$env:ProgramFiles\Android\Android Studio\jbr" }
if (!(Test-Path 'android\prosa.jks')) {
    $b = New-Object byte[] 24
    [Security.Cryptography.RandomNumberGenerator]::Create().GetBytes($b)
    $senha = -join ($b | ForEach-Object { $_.ToString('x2') })
    $jks = "$PSScriptRoot\android\prosa.jks"
    & "$env:JAVA_HOME\bin\keytool.exe" -genkeypair -keystore $jks -alias prosa -keyalg RSA -keysize 3072 -validity 20000 -dname 'CN=Prosa' -storepass $senha -keypass $senha
    if ($LASTEXITCODE) { throw 'Nao consegui criar a chave de assinatura.' }
    Set-Content 'android\chave.properties' "senha=$senha" -Encoding ascii
    Write-Host 'Chave de assinatura criada. Guarde uma copia de android\prosa.jks e android\chave.properties.'
}
$env:ANDROID_HOME = $sdk
& android\gradlew.bat -p android assembleRelease
if ($LASTEXITCODE) { throw 'A montagem do APK falhou.' }
$v = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
New-Item -ItemType Directory -Force 'dist' | Out-Null
Copy-Item 'android\app\build\outputs\apk\release\app-release.apk' "dist\Prosa-$v.apk"
Write-Host "Pronto: dist\Prosa-$v.apk"
