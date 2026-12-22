#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
echo 'Cleaning build artifacts'
rm -rf GUI/.build build backend/target tui/target
