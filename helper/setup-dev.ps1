$ErrorActionPreference = 'Stop'
uv run --no-project --python 3.13 "$PSScriptRoot/dev.py" setup @args
exit $LASTEXITCODE
