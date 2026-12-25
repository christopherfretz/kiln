#!/bin/bash
# CXX="<compiler> [-fclang-compat=19]" ./run.sh
cd "$(dirname "$0")" && . ../lib.sh && for p in */; do one "$PWD/${p%/}"; done
