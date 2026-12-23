#!/bin/bash
while [ -d /proc/$1 ]; do sleep 3; done; exec $2
