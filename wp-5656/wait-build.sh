#!/bin/bash
# wait-build.sh <log>: until the build log says finished or failed
until grep -q "Finished\|^error\|could not compile" "$1"; do sleep 3; done; tail -3 "$1"
