$ErrorActionPreference = "Stop"
Set-StrictMode -Version Latest

$root = Split-Path -Parent $PSScriptRoot
$validator = Join-Path $root ".toolchain\agave-2.1.0\solana-release\bin\solana-test-validator.exe"
$joshProgram = Join-Path $root "target\deploy\josh_prize_vault.so"
$switchboardProgram = Join-Path $root "target\fixtures\switchboard_on_demand.so"
$fixtureRoot = Join-Path $root ".local-only\validator-fixtures"
$commonFixtures = Join-Path $fixtureRoot "common"
$switchboardFixtures = Join-Path $fixtureRoot "switchboard"
$fakeSwitchboardFixtures = Join-Path $fixtureRoot "fake-switchboard"
$joshProgramFixtures = Join-Path $fixtureRoot "josh-program"
$timeoutFixtures = Join-Path $root ".local-only\timeout-fixtures"
$runtimeStatePath = Join-Path $fixtureRoot "runtime-state.json"
$target = Join-Path $root "target"
$joshProgramId = "32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu"
$switchboardProgramId = "SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv"

foreach ($required in @($validator, $joshProgram, $switchboardProgram)) {
    if (-not (Test-Path -LiteralPath $required -PathType Leaf)) {
        throw "Required validator artifact is missing: $required"
    }
}

New-Item -ItemType Directory -Force -Path $target | Out-Null
Push-Location $root

function Wait-ForValidator {
    param(
        [Parameter(Mandatory = $true)] [int] $Port,
        [Parameter(Mandatory = $true)] [System.Diagnostics.Process] $Process
    )
    $uri = "http://127.0.0.1:$Port"
    $body = '{"jsonrpc":"2.0","id":1,"method":"getHealth"}'
    for ($attempt = 0; $attempt -lt 120; $attempt++) {
        if ($Process.HasExited) {
            throw "Validator exited before RPC became healthy (exit $($Process.ExitCode))."
        }
        try {
            $response = Invoke-RestMethod -Method Post -Uri $uri -ContentType "application/json" -Body $body -TimeoutSec 2
            if ($response.result -eq "ok") {
                return
            }
        } catch {
            Start-Sleep -Milliseconds 500
        }
    }
    throw "Validator RPC at $uri did not become healthy."
}

function Start-LocalValidator {
    param(
        [Parameter(Mandatory = $true)] [string] $Name,
        [Parameter(Mandatory = $true)] [int] $RpcPort,
        [Parameter(Mandatory = $true)] [int] $FaucetPort,
        [Parameter(Mandatory = $true)] [string] $Ledger,
        [Parameter(Mandatory = $true)] [string[]] $ExtraArguments
    )
    $stdout = Join-Path $target "$Name-validator.stdout.log"
    $stderr = Join-Path $target "$Name-validator.stderr.log"
    $arguments = @(
        "--ledger", $Ledger,
        "--rpc-port", "$RpcPort",
        "--faucet-port", "$FaucetPort",
        "--dynamic-port-range", "$($RpcPort + 100)-$($RpcPort + 199)",
        "--quiet"
    ) + $ExtraArguments
    $process = Start-Process -FilePath $validator -ArgumentList $arguments -PassThru `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr -WindowStyle Hidden
    Wait-ForValidator -Port $RpcPort -Process $process
    Start-Sleep -Seconds 3
    return $process
}

function Stop-LocalValidator {
    param([System.Diagnostics.Process] $Process)
    if ($null -ne $Process -and -not $Process.HasExited) {
        Stop-Process -Id $Process.Id -Force
        $Process.WaitForExit(10000) | Out-Null
    }
}

$fakeProcess = $null
$realProcess = $null
try {
    node scripts/prepare-validator-fixtures.mjs
    if ($LASTEXITCODE -ne 0) { throw "Fixture preparation failed with exit code $LASTEXITCODE." }

    $fakeLedger = Join-Path $target "validator-fake-ledger"
    $fakeProcess = Start-LocalValidator -Name "fake" -RpcPort 8898 -FaucetPort 9901 -Ledger $fakeLedger -ExtraArguments @(
        "--reset",
        "--account-dir", $commonFixtures,
        "--account-dir", $switchboardFixtures,
        "--account-dir", $fakeSwitchboardFixtures,
        "--account-dir", $joshProgramFixtures
    )
    node tests/validator-integration.mjs --mode=fake --rpc=http://127.0.0.1:8898
    if ($LASTEXITCODE -ne 0) { throw "Fake-program validator suite failed with exit code $LASTEXITCODE." }
    Stop-LocalValidator -Process $fakeProcess
    $fakeProcess = $null

    $realLedger = Join-Path $target "validator-real-ledger"
    $realProcess = Start-LocalValidator -Name "real-setup" -RpcPort 8899 -FaucetPort 9902 -Ledger $realLedger -ExtraArguments @(
        "--reset",
        "--account-dir", $commonFixtures,
        "--account-dir", $switchboardFixtures,
        "--account-dir", $joshProgramFixtures,
        "--bpf-program", $switchboardProgramId, $switchboardProgram
    )
    node tests/validator-integration.mjs --mode=real-setup --rpc=http://127.0.0.1:8899
    if ($LASTEXITCODE -ne 0) { throw "Real validator setup suite failed with exit code $LASTEXITCODE." }

    if (Test-Path -LiteralPath $timeoutFixtures) {
        Remove-Item -LiteralPath $timeoutFixtures -Recurse -Force
    }

    node scripts/prepare-timeout-fixtures.mjs
    if ($LASTEXITCODE -ne 0) { throw "Timeout fixture preparation failed with exit code $LASTEXITCODE." }

    node tests/validator-happy-path.mjs --rpc=http://127.0.0.1:8899
    if ($LASTEXITCODE -ne 0) { throw "Real reveal/claim happy-path suite failed with exit code $LASTEXITCODE." }

    Stop-LocalValidator -Process $realProcess
    $realProcess = $null

    $timeoutLedger = Join-Path $target "validator-timeout-ledger"
    $realProcess = Start-LocalValidator -Name "real-abort" -RpcPort 8899 -FaucetPort 9902 -Ledger $timeoutLedger -ExtraArguments @(
        "--reset",
        "--account-dir", $commonFixtures,
        "--account-dir", $switchboardFixtures,
        "--account-dir", $joshProgramFixtures,
        "--account-dir", $timeoutFixtures,
        "--bpf-program", $switchboardProgramId, $switchboardProgram
    )

    node tests/validator-integration.mjs --mode=real-abort --rpc=http://127.0.0.1:8899
    if ($LASTEXITCODE -ne 0) { throw "Real validator abort suite failed with exit code $LASTEXITCODE." }

    Write-Output "REAL VALIDATOR FULL SUITE PASSED"
} finally {
    Stop-LocalValidator -Process $fakeProcess
    Stop-LocalValidator -Process $realProcess
    Pop-Location
}
