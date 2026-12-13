#!/bin/sh
# Click (or "rclick", "scroll STEPS", "drag X1 Y1") at x y on the container's headless display via the virtual pointer service.
U=$(dirname "$0")/u.sh
if [ "$1" = rclick ]; then $U sh -c "echo 'rclick $2 $3' > /run/user/1000/vp.fifo"; sleep "${4:-1}"; exit; fi
if [ "$1" = drag ]; then $U sh -c "echo 'drag $2 $3 $4 $5' > /run/user/1000/vp.fifo"; sleep 2; exit; fi
if [ "$1" = scroll ]; then $U sh -c "echo 'scroll $2 $3 $4' > /run/user/1000/vp.fifo"; sleep 1; exit; fi
$U sh -c "echo 'click $1 $2' > /run/user/1000/vp.fifo"
sleep "${3:-1}"
