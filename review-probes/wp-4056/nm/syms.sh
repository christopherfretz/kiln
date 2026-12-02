#!/bin/bash
# usage: syms.sh compiler file [flags...]  -> sorted "linkage name" lines for defines/declares/globals
C=$1; F=$2; shift 2
$C -O0 -S -emit-llvm "$@" "$F" -o - 2>/dev/null | perl -ne '
 if (/^define\s+(.*?)@("?[^\s(]+"?)\(/) { my ($a,$n)=($1,$2); my $l = ($a =~ /^(linkonce_odr|weak_odr|internal|private|available_externally|linkonce|weak)\b/) ? $1 : "external"; print "def $l $n\n"; }
 elsif (/^declare\s+.*?@("?[^\s(]+"?)\(/) { print "decl $1\n"; }
 elsif (/^@("?[^\s=]+"?)\s*=\s*(.*)$/) { my ($n,$r)=($1,$2); next if $n =~ /^\.str|^__const|^\.ref/; my $l = ($r =~ /^(linkonce_odr|weak_odr|internal|private|available_externally|external|extern_weak|linkonce|weak)\b/) ? $1 : "strong"; print "gv $l $n\n"; }' | grep -v -E '@llvm|\.str' | sort -u
