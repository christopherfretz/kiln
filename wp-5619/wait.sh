#!/bin/bash
# wait.sh <log>: up to 110 s for rc= in the log, then its tail
for i in $(seq 1 22); do grep -q '^rc=' $B/wp-5619-probes/$1 2>/dev/null && break; sleep 5; done; grep -v "Compiling\|^$" $B/wp-5619-probes/$1 2>/dev/null | tail -${2:-30}; date +%T
