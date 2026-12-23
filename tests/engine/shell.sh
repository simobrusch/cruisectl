#!/bin/sh
# The shell of the engines in these tests. First, it tells whether it was started
# to ignore HUP, INT, QUIT, TSTP, TTIN or TTOU, since an interactive one can
# switch them on again.
ignored=$(sed -n 's/^SigIgn:[[:space:]]*//p' /proc/self/status)
echo "Ignored: $((0x$ignored & 0x380007))"
exec /bin/sh
