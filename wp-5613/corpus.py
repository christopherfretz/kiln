#!/usr/bin/env python3
# corpus.py <kiln> <outdir> <list>: keys dump of every corpus test (its own //@ std / flags line where present), 22 and x86_64
import subprocess,sys,os,re,hashlib
from concurrent.futures import ThreadPoolExecutor
K,O,L=sys.argv[1:4]; R='$B/worktrees/wp-5613/'; os.makedirs(O,exist_ok=True)
def one(f):
    s=open(R+f,errors='replace').read(6000)
    m=re.search(r'//@ *args: *(.*)',s); fl=m.group(1).split() if m else []
    fl=[x for x in fl if not re.search(r'%\{|--target|^-o|^-c$|^-S$|^-E$|dump|written|-fsyntax|clang-compat|^-emit',x)]
    m=re.search(r'//@ *std: *(\S+)',s); std=[] if any(x.startswith('-std') for x in fl) else ['-std='+(m.group(1).split(',')[0] if m else 'c++20')]
    n=hashlib.md5(f.encode()).hexdigest()[:16]
    try: p=subprocess.run([K,'--target='+os.environ.get('TT','x86_64-unknown-linux-gnu'),'-fsyntax-only','-w','-fclang-compat='+os.environ.get('LV','22'),'-fkiln-written-ref-keys','-fkiln-dump-written-refs',*std,*fl,f],cwd=R,capture_output=True,timeout=120)
    except subprocess.TimeoutExpired: return f'{n}\t{f}\tTIMEOUT'
    open(f'{O}/{n}.dump','wb').write(p.stdout); open(f'{O}/{n}.err','wb').write(p.stderr)
    return f'{n}\t{f}\t{p.returncode}'
with ThreadPoolExecutor(6) as ex: open(f'{O}/index.tsv','w').write('\n'.join(ex.map(one,[l.strip() for l in open(L)]))+'\n')
