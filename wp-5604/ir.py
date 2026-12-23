#!/usr/bin/env python3
"""ir.py CLANG args... : start-up actions in -O0 IR: total and those of variables with template arguments"""
import subprocess,sys,re
r=subprocess.run([sys.argv[1],'-w','-S','-emit-llvm','-O0','-o','-']+sys.argv[2:],capture_output=True,text=True)
if r.returncode: print('rc',r.returncode,r.stderr.strip().split('\n')[0][:150]); sys.exit(1)
fn=[]; body=None
for l in r.stdout.split('\n'):
    m=re.match(r'define .*@(__cxx_global_var_init[.\d]*|"?__cxx_global_var_init[^(]*)\(',l)
    if m: body=[l]; fn.append(body)
    elif body is not None:
        body.append(l)
        if l=='}': body=None
def dem(n): return subprocess.run(['c++filt',n],capture_output=True,text=True).stdout.strip()
inst=[];allv=[]
for b in fn:
    names=re.findall(r'comdat\(\$([^)]+)\)',b[0])
    g=[x for l in b[1:] for x in re.findall(r'@"?(_ZGV\w+|_Z\w+|\w+)(?![\w(])',l) if not re.match(r'\.str|__dso_handle|__cxx|__const',x)]
    g=[x for x in g if not re.match(r'_ZN?.*[CD][12]E',x) or x.startswith('_ZGV')]
    v=(names or [x[4:] and '_Z'+x[4:] for x in g if x.startswith('_ZGV')] or [x for x in g if not x.startswith('__')] or ['?'])[0]
    d=dem(v); allv.append(d)
    if '<' in d: inst.append(d)
print(f"total={len(allv)} inst={len(inst)} | {'; '.join(allv)[:300]}")
