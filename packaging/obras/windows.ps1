<#
.SYNOPSIS
  Obras CAD para Windows (x64): compila, monta o instalador MSI e o zip portátil.

.DESCRIPTION
  Saída em dist\obras (ou $env:DIST):
    ObrasCAD-Windows.msi            instalador (Program Files\Obras CAD, atalhos no Iniciar e na área de trabalho)
    ObrasCAD-Windows-portatil.zip   pasta "Obras CAD" com ObrasCAD.exe, roda sem instalar

  Os dois levam também o cadcraft-cli.exe do Obras CAD, o servidor MCP que liga o Claude ao programa
  (docs/obras/agentes.md).

  Assinatura (docs/obras/assinatura.md): o .exe e o .msi são assinados pelo packaging/windows/sign.ps1
  do original quando há os segredos (Azure Trusted Signing: AZURE_TENANT_ID, AZURE_CLIENT_ID,
  AZURE_CLIENT_SECRET, AZURE_SIGNING_ENDPOINT, AZURE_SIGNING_ACCOUNT, AZURE_CERT_PROFILE; ou um PFX:
  WINDOWS_CERTIFICATE, WINDOWS_CERTIFICATE_PASSWORD). Sem eles, seguem sem assinatura, e na primeira
  abertura o Windows pode mostrar "O Windows protegeu o computador" (Mais informações > Executar assim
  mesmo). O C runtime vai dentro do .exe (+crt-static), então não precisa do Visual C++ redistribuível.

  -SoCompilar só compila (o CI compila sem os segredos e assina num passo à parte, com -SemCompilar).

  Precisa: Rust (MSVC), o Windows SDK (rc.exe, para o ícone do .exe) e o WiX v5 com a extensão de
  interface:
    dotnet tool install --global wix --version 5.0.2
    wix extension add -g WixToolset.UI.wixext/5.0.2

  O empacotamento do original (packaging/windows/package.ps1) continua como veio.

.EXAMPLE
  pwsh packaging/obras/windows.ps1
  pwsh packaging/obras/windows.ps1 -SemCompilar
  pwsh packaging/obras/windows.ps1 -SoCompilar
#>
param([switch] $SemCompilar, [switch] $SoCompilar)
$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path

function Invoke-Native([string] $What, [scriptblock] $Block) {
  Write-Output "==> $What"
  & $Block
  if ($LASTEXITCODE -ne 0) { throw "$What falhou (código $LASTEXITCODE)" }
}

# Texto simples -> RTF (a página de licença do instalador), com acentos como \uN.
function ConvertTo-Rtf([string[]] $Lines) {
  $sb = [System.Text.StringBuilder]::new('{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Segoe UI;}}\f0\fs17 ')
  foreach ($line in $Lines) {
    foreach ($ch in $line.ToCharArray()) {
      $code = [int]$ch
      if ($ch -eq '\' -or $ch -eq '{' -or $ch -eq '}') { [void]$sb.Append('\').Append($ch) }
      elseif ($code -lt 128) { [void]$sb.Append($ch) }
      else { [void]$sb.Append("\u$code?") }
    }
    [void]$sb.Append('\par ')
  }
  [void]$sb.Append('}')
  return $sb.ToString()
}

# A versão fica num lugar só: [workspace.package] version no Cargo.toml.
$Version = $env:CADCRAFT_VERSION
if (-not $Version) {
  $inPkg = $false
  foreach ($line in Get-Content (Join-Path $Root 'Cargo.toml')) {
    if ($line -match '^\s*\[') { $inPkg = ($line.Trim() -eq '[workspace.package]'); continue }
    if ($inPkg -and $line -match '^\s*version\s*=\s*"([^"]+)"') { $Version = $Matches[1]; break }
  }
}
if (-not $Version) { throw 'não achei [workspace.package] version no Cargo.toml' }
# A versão do MSI é só numérica (X.Y.Z).
$MsiVersion = ($Version -split '-')[0]

$Target = 'x86_64-pc-windows-msvc'
$Dist = if ($env:DIST) { $env:DIST } else { Join-Path $Root 'dist\obras' }
$TargetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $Root 'target' }
New-Item -ItemType Directory -Force -Path $Dist | Out-Null
if (-not $env:CADCRAFT_BUILD_SHA) { $env:CADCRAFT_BUILD_SHA = (git -C $Root rev-parse HEAD 2>$null) }
if (-not $env:CADCRAFT_BUILD_DATE) { $env:CADCRAFT_BUILD_DATE = (Get-Date).ToUniversalTime().ToString('yyyy-MM-dd') }
Write-Output "Obras CAD $Version para Windows x64"

if (-not $SemCompilar) {
  $env:CADCRAFT_BUILD_CHANNEL = 'stable'
  # C runtime estático, só no alvo (os build scripts do host não mudam).
  $env:CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_RUSTFLAGS = '-C target-feature=+crt-static'
  # Falha (em vez de só avisar) se o ícone e os dados da versão não entrarem no .exe.
  $env:CADCRAFT_REQUIRE_WINRES = '1'
  Invoke-Native "cargo build ($Target)" { cargo build --release --locked -p cadcraft -p cadcraft-cli --target $Target }
}
if ($SoCompilar) { return }
# O que o Windows mostra na assinatura (packaging/windows/sign.ps1).
$env:SIGN_DESCRIPTION = 'Obras CAD'
$env:SIGN_URL = 'https://obras.eng.br'
$Sign = Join-Path $Root 'packaging\windows\sign.ps1'
$Built = Join-Path $TargetDir "$Target\release\cadcraft.exe"
if (-not (Test-Path -LiteralPath $Built)) { throw "$Built não existe; rode sem -SemCompilar" }
$BuiltCli = Join-Path $TargetDir "$Target\release\cadcraft-cli.exe"
if (-not (Test-Path -LiteralPath $BuiltCli)) { throw "$BuiltCli não existe; rode sem -SemCompilar" }

# O .exe precisa ser x64 e de janela (subsistema 2), para não abrir um console junto.
$bytes = [System.IO.File]::ReadAllBytes($Built)
$pe = [BitConverter]::ToInt32($bytes, 0x3C)
$machine = [BitConverter]::ToUInt16($bytes, $pe + 4)
$subsystem = [BitConverter]::ToUInt16($bytes, $pe + 0x5C)
if ($machine -ne 0x8664) { throw "cadcraft.exe é para a máquina 0x$('{0:X}' -f $machine), esperado x64" }
if ($subsystem -ne 2) { throw "cadcraft.exe tem subsistema $subsystem, esperado 2 (janela)" }
$info = (Get-Item -LiteralPath $Built).VersionInfo
if ($info.ProductName -ne 'Obras CAD') { throw "o .exe se chama '$($info.ProductName)', esperado 'Obras CAD' (apps/cadcraft/build.rs)" }

$Stage = Join-Path $TargetDir 'obras-windows'
Remove-Item -Recurse -Force $Stage -ErrorAction SilentlyContinue
$Docs = Join-Path $Stage 'docs'
New-Item -ItemType Directory -Force -Path $Docs | Out-Null
Copy-Item -LiteralPath $Built -Destination (Join-Path $Stage 'ObrasCAD.exe')
Copy-Item -LiteralPath $BuiltCli -Destination (Join-Path $Stage 'cadcraft-cli.exe')
foreach ($f in 'LICENSE-MIT', 'LICENSE-APACHE', 'NOTICE', 'ATTRIBUTION.md') { Copy-Item -LiteralPath (Join-Path $Root $f) -Destination $Docs }
if ($env:CRAFT_FONTS_DIR) {
  foreach ($ofl in Get-ChildItem -Path (Join-Path $env:CRAFT_FONTS_DIR 'fonts\*\OFL.txt') -File -ErrorAction SilentlyContinue) {
    Copy-Item -LiteralPath $ofl.FullName -Destination (Join-Path $Docs "OFL-$($ofl.Directory.Name).txt")
  }
}

# O programa responde antes de empacotar (sem abrir janela).
$out = Join-Path $Stage 'versao.txt'
$p = Start-Process -FilePath (Join-Path $Stage 'ObrasCAD.exe') -ArgumentList '--version' -RedirectStandardOutput $out -NoNewWindow -PassThru
if (-not $p.WaitForExit(120000)) { $p.Kill(); throw 'ObrasCAD.exe --version não respondeu em 2 minutos' }
if ($p.ExitCode -ne 0) { throw "ObrasCAD.exe --version terminou com o código $($p.ExitCode)" }
Get-Content -LiteralPath $out
Remove-Item -LiteralPath $out
# O CLI (o servidor MCP) responde também.
Invoke-Native 'cadcraft-cli --version' { & (Join-Path $Stage 'cadcraft-cli.exe') --version }
# Assina os .exe que vão no MSI e no portátil (sem os segredos, avisa e segue sem assinatura).
& $Sign (Join-Path $Stage 'ObrasCAD.exe') (Join-Path $Stage 'cadcraft-cli.exe')

# ---- MSI ---------------------------------------------------------------------------------------
$License = Join-Path $Stage 'licenca.rtf'
$licenseLines = @(
  'Obras CAD',
  '',
  'Baseado no CADCraft, da equipe ArtCraft (https://github.com/storytold/cadcraft). Feito para o Obras (https://obras.eng.br).',
  '',
  'O programa e as modificações seguem a licença MIT ou a Apache 2.0, à sua escolha. Os textos completos ficam na pasta do programa (LICENSE-MIT e LICENSE-APACHE), com o NOTICE e o ATTRIBUTION.md.',
  '',
  'O Obras CAD não é feito, patrocinado nem endossado pela equipe ArtCraft nem pela Autodesk. AutoCAD e DWG são marcas da Autodesk, Inc.',
  '',
  '----------------------------------------',
  ''
) + (Get-Content -LiteralPath (Join-Path $Root 'LICENSE-MIT'))
[System.IO.File]::WriteAllText($License, (ConvertTo-Rtf $licenseLines), [System.Text.Encoding]::ASCII)

$Msi = Join-Path $Dist 'ObrasCAD-Windows.msi'
Remove-Item -Force -ErrorAction SilentlyContinue $Msi
Invoke-Native 'wix build' {
  wix build (Join-Path $PSScriptRoot 'obras-cad.wxs') -arch x64 -culture pt-BR -ext WixToolset.UI.wixext `
    -d "Version=$MsiVersion" -d "StageDir=$Stage" -d "DocsDir=$Docs" -d "LicenseRtf=$License" `
    -d "IconPath=$(Join-Path $Root 'assets\app-icon\cadcraft.ico')" `
    -o $Msi
}
Remove-Item -Force -ErrorAction SilentlyContinue ([IO.Path]::ChangeExtension($Msi, '.wixpdb'))
& $Sign $Msi

# ---- zip portátil ------------------------------------------------------------------------------
$Portable = Join-Path $TargetDir 'obras-windows-portatil\Obras CAD'
Remove-Item -Recurse -Force (Split-Path $Portable) -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force -Path $Portable | Out-Null
Copy-Item -LiteralPath (Join-Path $Stage 'ObrasCAD.exe') -Destination $Portable
Copy-Item -LiteralPath (Join-Path $Stage 'cadcraft-cli.exe') -Destination $Portable
Copy-Item -Path (Join-Path $Docs '*') -Destination $Portable
# Com este arquivo ao lado do .exe, as configurações e os registros ficam na pasta CADCraftData,
# também ao lado do .exe (apps/cadcraft/src/portable.rs), e nada vai para o perfil do usuário.
Set-Content -LiteralPath (Join-Path $Portable 'portable.txt') -Encoding Ascii -Value 'Obras CAD portatil: as configuracoes e os registros ficam na pasta CADCraftData, ao lado do programa.'
$Zip = Join-Path $Dist 'ObrasCAD-Windows-portatil.zip'
Remove-Item -Force $Zip -ErrorAction SilentlyContinue
Compress-Archive -Path $Portable -DestinationPath $Zip

Get-Item $Msi, $Zip | Format-Table Name, Length
