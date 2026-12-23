#!/bin/bash
# sum <kiln> <args...> : one summary line
"$@" -w -fsyntax-only -fkiln-dump-startup-summary --target=x86_64-unknown-linux-gnu
