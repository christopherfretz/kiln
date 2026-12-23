import subprocess,os,re,shlex,concurrent.futures as cf
from collections import Counter
root='$B/worktrees/wp-5645'; K='$B/target-wp-5685-mut/debug/kiln++'
fs=[f for f in subprocess.check_output('grep -rlE "requires|concept" tests/conformance --include=*.cpp',shell=True,cwd=root,text=True).split() if re.search(r'\][ ]*(<|\()',open(os.path.join(root,f),errors='replace').read())]
env=dict(os.environ,KILN_VERIFY_WRITTEN_REFS='1')
def one(f):
    s=open(os.path.join(root,f),errors='replace').read(); m=re.search(r'^//@ std: *(\S+)',s,re.M)
    try: p=subprocess.run([K,'--target=x86_64-unknown-linux-gnu','-std='+(m[1] if m else 'c++26'),'-fsyntax-only','-w','-fkiln-written-ref-keys','-fkiln-dump-written-refs','-fkiln-dump-selection-coverage',f],cwd=root,env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE,timeout=240)
    except subprocess.TimeoutExpired: return f,['TIMEOUT']
    return f,[l for l in p.stderr.decode(errors='replace').split('\n') if 'PROBE' in l or 'paired selection' in l]
C=Counter(); n=0
with cf.ThreadPoolExecutor(2) as e:
    for f,L in e.map(one,fs):
        n+=1
        for l in L: C[l]+=1
        if any('twin' in l or 'own' in l for l in L): print(f,Counter(L))
print(n,C)
