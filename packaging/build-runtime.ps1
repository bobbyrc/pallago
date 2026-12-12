# Builds build/runtime/ for this OS: exactly what goes into the app's resources. See build_runtime.py.
$ErrorActionPreference = 'Stop'
uv run --no-project --python 3.13 "$PSScriptRoot/build_runtime.py" @args
exit $LASTEXITCODE
