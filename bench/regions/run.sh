#!/bin/sh
# Run a command in the bench container with the host GPU, without the NVIDIA
# container toolkit: pass the device nodes and bind the driver's user-space libs.
set -e
cd "$(dirname "$0")"
L=/usr/lib
v=$(readlink -f $L/libcuda.so.1 | sed 's/.*\.so\.//')
libs=""
for l in libcuda libnvidia-ml libnvidia-ptxjitcompiler libnvidia-nvvm; do
  f=$(ls $L/$l.so.$v)
  for n in $(ls $L/$l.so* | xargs -n1 basename); do libs="$libs -v $f:/usr/local/nvidia/lib/$n:ro"; done
done
devs=""
for d in /dev/nvidia0 /dev/nvidiactl /dev/nvidia-uvm /dev/nvidia-uvm-tools; do devs="$devs --device $d"; done
exec podman run --rm $devs $libs -v glint-hf:/hf -v "$PWD":/bench:Z --security-opt label=disable glint-bench "$@"
