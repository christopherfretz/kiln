#!/bin/bash
P=$B/wp-5560-probes; while [ -d /proc/$1 ]; do sleep 5; done; $P/gates.sh g6-cutrows cutrows
