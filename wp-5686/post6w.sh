#!/bin/bash
# starts the WP-5686 corpus key diff once the level 19 IR run of WP-5685 is over (limit: 8 kiln processes)
while [ -d /proc/2944690 ]; do sleep 5; done
exec $B/wp-5686-probes/post6.sh h1
