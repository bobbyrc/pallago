$ErrorActionPreference = 'Stop'
uv run --no-project --python 3.13 "$PSScriptRoot/dev.py" test @args
exit $LASTEXITCODE
