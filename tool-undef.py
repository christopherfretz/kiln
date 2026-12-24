"""undef.py <out dir> <set>: entries that filter exception (a) adds, per unit; for llvm20 also the undefined symbols of the -O0 module"""
import sys,re
src=open('PROBES/count.py').read(); D,S=sys.argv[1:3]
exec(src[:src.index('T=collections.Counter()')].replace("emit_count'","emit_undef'"))
sys.path.insert(0,'PROBES')
T=collections.Counter()
def ir(a):
    r=subprocess.run(['PROBES/rel/kiln++','-w',*[x for x in a if x not in('-c','-fsyntax-only')],'-S','-emit-llvm','-o','-'],capture_output=True,text=True,timeout=600,preexec_fn=pre).stdout
    f=lambda s: s.strip('"').lstrip('\\01')
    return {f(m) for m in re.findall(r'^declare .*?@("[^"]*"|[\w.$]+)\(',r,re.M)}|{f(m) for m in re.findall(r'^@("[^"]*"|[\w.$]+) = (?:external|extern_weak) ',r,re.M)}
def full(u): n,r,e=one(u); return n,r,e,(ir(u[1]) if S in('llvm20','hdr') and r is not None and not r.returncode else None)
with cf.ThreadPoolExecutor(2) as ex:
    for n,r,e,o in ex.map(full,U):
        if r is None or r.returncode: print(f'{n}\tMISSING rc={r and r.returncode} {e}',flush=True); continue
        c={k:int(v) for _,k,v in (l.split('\t') for l in r.stdout.splitlines() if l.startswith('count\t'))}; T.update(c); T['units']+=1
        un=[l.split('\t') for l in r.stdout.splitlines() if l.startswith('undef\t')]
        use=[x for x in un if x[2].split()[-1]=='use']; der=[x for x in un if x[2].split()[-1]=='derived']; ex_=''
        T['A direct']+=len(use); T['A derived only']+=len(der)
        if o is not None:
            names=lambda l: {s for x in l for s in x[4].split(' ')}
            hit=lambda l: sum(any(s in o for s in x[4].split(' ')) for x in l)
            o2={s for s in o if not s.startswith(('llvm.','__cxa','__gxx','_ZTV','_ZTI','_ZTS','_ZTT','_ZTH','_ZTW'))}
            miss=o2-names(un); T['A direct, undefined in the module']+=hit(use); T['A derived, undefined in the module']+=hit(der); T['module undefined']+=len(o2); T['module undefined without entry']+=len(miss)
            ex_=f'\tin module: direct {hit(use)} derived {hit(der)} of {len(o2)}, without entry {len(miss)} {sorted(miss)[:6]}'
        print(f'{n}\tdirect={len(use)} derived={len(der)}{ex_}',flush=True)
print('---- totals'); [print(f'{v}\t{k}') for k,v in sorted(T.items())]
