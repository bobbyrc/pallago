#!/usr/bin/env bash
set -euo pipefail
exec uv run --no-project --python 3.13 "$(dirname "${BASH_SOURCE[0]}")/dev.py" setup "$@"
