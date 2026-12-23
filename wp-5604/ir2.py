#!/usr/bin/env python3
"""ir2.py CLANG args...: as ir.py, but a start-up function is named by the variable it initializes:
comdat, else guard, else the store target / object argument / atexit object. '?' = not found."""
import subprocess,sys,re
r=subprocess.run([sys.argv[1],'-w','-S','-emit-llvm','-O0','-o','-']+sys.argv[2:],capture_output=True,text=True)
if r.returncode: print('rc',r.returncode,r.stderr.strip().split('\n')[0][:150]); sys.exit(1)
fn=[];body=None;glob=set()
for l in r.stdout.split('\n'):
    m=re.match(r'@"?([\w.$]+)"? = .*\b(global|constant)\b',l)
    if m: glob.add(m[1])
    if re.match(r'define .*@"?__cxx_global_var_init',l): body=[l]; fn.append(body)
    elif body is not None:
        body.append(l)
        if l=='}': body=None
def dem(n): return subprocess.run(['c++filt',n],capture_output=True,text=True).stdout.strip()
allv=[];inst=0
for b in fn:
    t='\n'.join(b[1:]); v=None
    m=re.search(r'comdat\(\$"?([\w.$]+)"?\)',b[0])
    g=re.search(r'@"?_ZGV(\w+)',t)
    if m: v=m[1]
    elif g: v='_Z'+g[1]
    else:
        c=[x for x in re.findall(r'__cxa_(?:thread_)?atexit\([^@]*@[^,]*, ptr @"?([\w.$]+)',t)]
        c+=[x for x in reversed(re.findall(r'store [^\n]*, ptr @"?([\w.$]+)',t))]
        c+=re.findall(r'threadlocal\.address[^(]*\(ptr[^@]*@"?([\w.$]+)',t)
        c+=re.findall(r'call [^@\n]*@"?[\w.$]+"?\(ptr[^@,)]*@"?([\w.$]+)',t)
        c+=re.findall(r'(?:getelementptr|memcpy)[^\n@]*@"?([\w.$]+)',t)
        c=[x for x in c if x in glob and not x.startswith('.')]
        v=c[0] if c else '?'
    d=dem(v); allv.append(d); inst+='<' in d and not d.startswith('?')
print(f"total={len(allv)} inst={inst} | {'; '.join(allv)[:300]}")
