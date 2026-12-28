[CmdletBinding()]
param(
    [string]$OutputPath,
    [switch]$Check
)

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\.."))
$excludedDirectories = @(".git", "node_modules", "target", "dist")
$legacyPatterns = [ordered]@{
    crate_package = "\bcor-(agent|router|provider|provider-openai|provider-anthropic|tools|db|protocol|domain|security)\b"
    crate_import = "\bcor_(agent|router|provider|provider_openai|provider_anthropic|tools|db|protocol|domain|security)\b"
    legacy_identifier = "\bcor[-_.][A-Za-z0-9_.-]+"
    app_identifier = "com\.cor\.desktop"
    database = "\bcor\.sqlite3\b"
    keychain = "\bcor\.credential(?:/|\b)"
    frontend_state = "(?:cor\.gate\.|data-cor-|\bcor_tmp\b)"
}

$files = Get-ChildItem -LiteralPath $repoRoot -Recurse -File | Where-Object {
    $relative = $_.FullName.Substring($repoRoot.Path.Length).TrimStart('\', '/')
    $normalized = $relative -replace '\\', '/'
    $segments = $relative -split '[\\/]'
    -not ($segments | Where-Object { $excludedDirectories -contains $_ }) -and
        $normalized -ne "docs/monolith-naming-inventory.json"
}

$findings = foreach ($file in $files) {
    $lineNumber = 0
    foreach ($line in Get-Content -LiteralPath $file.FullName) {
        $lineNumber++
        foreach ($entry in $legacyPatterns.GetEnumerator()) {
            if ($line -match $entry.Value) {
                [PSCustomObject]@{
                    category = $entry.Key
                    path = $file.FullName.Substring($repoRoot.Path.Length).TrimStart('\', '/')
                    line = $lineNumber
                    text = $line.Trim()
                }
            }
        }
    }
}

if ($OutputPath) {
    $absoluteOutput = [System.IO.Path]::GetFullPath((Join-Path (Get-Location) $OutputPath))
    $findings | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath $absoluteOutput -Encoding utf8
    Write-Host "Naming inventory written to $absoluteOutput"
} elseif (-not $Check) {
    $findings | Format-Table -AutoSize
}

if ($Check) {
    $forbiddenExtensions = @(".toml", ".rs", ".ps1")
    $forbidden = $findings | Where-Object {
        $extension = [System.IO.Path]::GetExtension($_.path)
        $_.category -in @("crate_package", "crate_import") -and $forbiddenExtensions -contains $extension
    }
    if ($forbidden) {
        $forbidden | Format-Table -AutoSize
        throw "legacy cor-* crate identifiers remain in Cargo/Rust/release files"
    }
    Write-Host "Naming crate gate passed; compatibility findings remain inventory-only."
}
