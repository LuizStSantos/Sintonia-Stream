# Instala o GStreamer oficial (MSVC x86_64, runtime + devel) no Windows.
# Uso: ./instalar-gstreamer-windows.ps1 -Versao 1.28.9
#
# A partir do GStreamer 1.28 o instalador é um .exe (Inno Setup) com o tipo
# "devel" = runtime + arquivos de desenvolvimento. No GitHub Actions também
# exporta PATH/PKG_CONFIG_PATH para os próximos passos.
param(
    [Parameter(Mandatory = $true)][string]$Versao,
    [string]$Destino = "C:\gstreamer\1.0\msvc_x86_64"
)
$ErrorActionPreference = "Stop"
$arquivo = "gstreamer-1.0-msvc-x86_64-$Versao.exe"
$url = "https://gstreamer.freedesktop.org/data/pkg/windows/$Versao/msvc/$arquivo"
# GST_CACHE_DIR (opcional) guarda o instalador entre execuções do CI.
$pasta = if ($env:GST_CACHE_DIR) { $env:GST_CACHE_DIR } elseif ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { $env:TEMP }
New-Item -ItemType Directory -Force $pasta | Out-Null
$instalador = Join-Path $pasta $arquivo
if (Test-Path $instalador) {
    Write-Host "Usando instalador em cache: $instalador"
} else {
    Write-Host "Baixando $url"
    Invoke-WebRequest -Uri $url -OutFile $instalador -MaximumRetryCount 4 -RetryIntervalSec 5
}

Write-Host "Instalando em $Destino"
$argumentos = @("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/SP-", "/TYPE=devel", "/DIR=$Destino")
$p = Start-Process -FilePath $instalador -ArgumentList $argumentos -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "instalador do GStreamer terminou com código $($p.ExitCode)" }

$bin = Join-Path $Destino "bin"
$pkgconfig = Join-Path $Destino "lib\pkgconfig"
if (-not (Test-Path (Join-Path $bin "pkg-config.exe"))) {
    Write-Host "pkg-config não veio com o GStreamer; instalando pkgconfiglite"
    choco install pkgconfiglite -y --no-progress
}
$env:PATH = "$bin;$env:PATH"
$env:PKG_CONFIG_PATH = $pkgconfig
if ($env:GITHUB_PATH) {
    Add-Content -Path $env:GITHUB_PATH -Value $bin
    Add-Content -Path $env:GITHUB_ENV -Value "PKG_CONFIG_PATH=$pkgconfig"
    Add-Content -Path $env:GITHUB_ENV -Value "GSTREAMER_1_0_ROOT_MSVC_X86_64=$Destino\"
}
& (Join-Path $bin "gst-inspect-1.0.exe") --version
