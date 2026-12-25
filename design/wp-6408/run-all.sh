#!/bin/bash
# CXX="<compiler> [-fclang-compat=19]" [ROUTE=src|1|2] ./run-all.sh: one row per program.
cd "$(dirname "$0")" && for f in ${ONLY:-F1 F15 F16 F17 F18 F20 F22 X}; do ./$f/run.sh; done
