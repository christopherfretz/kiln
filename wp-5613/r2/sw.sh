ulimit -c 0
J=8 python3 dumpdiff.py $B/bin/main-15068a2d8/kiln++ $B/wp-5619-probes/bin-final/kiln++ $PWD/dd5619 $(cat changed.txt)
J=8 python3 dumpdiff.py $B/bin/main-15068a2d8/kiln++ $PWD/binF/kiln++ $PWD/ddT $(cat targ.txt)
