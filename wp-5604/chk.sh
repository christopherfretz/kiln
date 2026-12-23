while IFS=$'\t' read -r n a; do echo "$n $(KILN_STARTUP_CHECK=1 $B/wp-5604-probes/bin4/kiln++ $a 2>&1 >/dev/null | grep -a '^startup-check' | cut -c1-600)"; done < $1
