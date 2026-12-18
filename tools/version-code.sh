#!/bin/sh
# 0.3.12 -> 312 (major*10000 + minor*100 + patch). Brukes som Android versionCode.
IFS=. read -r a b c <<V
$1
V
echo $(( ${a:-0} * 10000 + ${b:-0} * 100 + ${c:-0} ))
