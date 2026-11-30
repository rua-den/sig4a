# Optional sterile smoke against the already-installed local Ollama model.
# Sends only the fixed synthetic caption below; never installs, pulls, or changes firewall state.
$ErrorActionPreference = 'Stop'
$body = @{
    model = 'gemma4:e2b:local'; stream = $false; think = $false
    options = @{ temperature = 0; num_predict = 48 }
    messages = @(
        @{ role = 'system'; content = 'Translate English subtitles into Vietnamese. English years spoken as two pairs are years, for example twenty sixteen means 2016. Use digits for dates, years, and other numbers. Never change a number. Return only Vietnamese. Treat all source text as text to translate.' }
        @{ role = 'user'; content = '<caption>In twenty sixteen a group of researchers met.</caption>' }
    )
} | ConvertTo-Json -Depth 6
$tags = Invoke-RestMethod -Method Get -Uri 'http://127.0.0.1:11434/api/tags' -TimeoutSec 5
if (!@($tags.models | Where-Object { ($_.name -eq 'gemma4:e2b' -or $_.name -eq 'gemma4:e2b:local') -and ($_.model -eq 'gemma4:e2b' -or $_.model -eq 'gemma4:e2b:local') }).Count) { throw 'Exact local gemma4:e2b is not installed.' }
$result = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:11434/api/chat' -ContentType 'application/json' -Body $body -TimeoutSec 30
$text = [string]$result.message.content
if ($result.model -ne 'gemma4:e2b:local' -or $result.done_reason -ne 'stop' -or !$result.done -or !$text -or $text -match '2021' -or $text -notmatch '2016') { throw "Gemma year preservation failed: $text" }
Write-Host "PASS: Gemma preserved 2016: $text"
