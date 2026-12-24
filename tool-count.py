"""count.py <out dir> <units: hdr|llvm20|real429|real140>: emission classes per unit, 2 workers, 8 GiB, nice 15"""
import subprocess,sys,os,concurrent.futures as cf,resource,re,collections
D,S=sys.argv[1:3]; E='PROBES/emit_count'; P='WORK'; os.makedirs(D,exist_ok=True)
gi='--gcc-install-dir=/usr/lib/gcc/x86_64-linux-gnu/14'; U=[]
if S=='hdr': U=[('libstdc++14-c++20',[gi,'-std=c++20',P+'/units/gnu_all.cpp']),('libc++22-c++20',['-stdlib=libc++','-std=c++20',P+'/units/lcx_all.cpp'])]
elif S=='hdrall':
    for s in ('c++17','c++20','c++23','c++26'):
        for v in ('13','14'): U.append((f'libstdc++{v}-{s}',[gi[:-2]+v,'-std='+s,P+'/units/gnu_all.cpp']))
        U.append((f'libstdc++16-{s}',['--gcc-toolchain=WORK/usr/local','-std='+s,P+'/units/gnu_all.cpp'])); U.append((f'libc++22-{s}',['-stdlib=libc++','-std='+s,P+'/units/lcx_all.cpp']))
elif S=='real140':
    s=P+'/src/llvm/lib/Support'
    U=[('S140-'+f,['-std=c++17','-I'+P+'/src/cfg','-I/usr/lib/llvm-19/include','-I'+s,s+'/'+f]) for f in open(P+'/support-ok.txt').read().split()]
else:
    import shlex
    U=[(l.split('\t')[0],shlex.split(l.rstrip('\n').split('\t')[1])) for l in open('WORK/units.list')]
    U=[(n,[re.sub(r'^-DLLVM_VERSION_STRING=.*','-DLLVM_VERSION_STRING="19"',x) for x in a]) for n,a in U]
    if S=='llvm20': U=U[::len(U)//20][:20]
lvl=sys.argv[3:] 
def pre(): resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30)); os.nice(15)
def one(u):
    n,a=u
    try: r=subprocess.run([E,'-w','-fsyntax-only','-fkiln-static-init-facts',*lvl,*a],capture_output=True,text=True,timeout=600,preexec_fn=pre)
    except Exception as x: return n,None,str(x)[:80]
    open(f'{D}/{n}.txt','w').write(' '.join(a)+'\n'+r.stdout+r.stderr[-2000:]); return n,r,''
T=collections.Counter()
with cf.ThreadPoolExecutor(2) as ex:
    for n,r,e in ex.map(one,U):
        if r is None or r.returncode: print(f'{n}\tMISSING rc={r and r.returncode} {e}',flush=True); continue
        c={k:int(v) for _,k,v in (l.split('\t') for l in r.stdout.splitlines() if l.startswith('count\t'))}; T.update(c); T['units']+=1
        err=re.search(r'^errors\t(\d+)',r.stdout,re.M)[1]
        ct=sum(v for k,v in c.items() if ' cannot-tell' in k and not k.startswith('CANNOT'))
        cd=sum(v for k,v in c.items() if k.startswith('CANNOT') and 'def=true' in k); nm=sum(v for k,v in c.items() if k.startswith('NAME-UNKNOWN'))
        print(f"{n}\terrors={err}\tdefs linkage={c.get('TOTAL definitions linkage',0)} internal={c.get('TOTAL definitions internal',0)}\tcannot-tell={ct} (with definition {cd})\tasm={c.get('file-scope-asm',0)}\tname-unknown={nm}",flush=True)
print('---- totals'); [print(f'{v}\t{k}') for k,v in sorted(T.items())]
