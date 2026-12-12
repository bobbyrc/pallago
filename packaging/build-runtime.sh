#!/usr/bin/env bash
# Builds build/runtime/ for this OS: exactly what goes into the app's resources. See build_runtime.py.
set -euo pipefail
exec uv run --no-project --python 3.13 "$(dirname "${BASH_SOURCE[0]}")/build_runtime.py" "$@"
