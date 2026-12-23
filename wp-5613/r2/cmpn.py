# once vs three: every key line set (rows, fail, misses, delegation; places and discarded-only name call sites) of the 'once' program is that of the 'three' and 'twice' programs
import resource; resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
import subprocess,sys,os,re,concurrent.futures as cf
K=sys.argv[1]; D='matrix'; n=0; bad=[]
def keys(f,lv):
    std=re.search(r'\.(c\+\+\d\d)\.cpp$',f)[1]
    p=subprocess.run(['nice','-n','15',K,'--target=x86_64-unknown-linux-gnu','-std='+std,'-fsyntax-only','-fclang-compat='+lv,'-fkiln-written-ref-keys','-fkiln-dump-written-refs']+(['-freflection'] if std=='c++26' else [])+[f],cwd=D,capture_output=True,text=True,timeout=300)
    assert p.returncode in(0,1),(f,p.returncode)
    return p.returncode,{re.sub(r'\bL?\d+:\d+(-\d+:\d+)?','',l) if 0 else l for l in p.stdout.splitlines() if l.startswith('keys  key=') and ' place=' not in l and ' discarded-only=' not in l}
def job(t):
    b,s,lv=t; a=keys(f'{b}-once.{s}',lv); out=[]
    for x in('twice','three'):
        c=keys(f'{b}-{x}.{s}',lv)
        if a!=c: out.append((b,s,lv,x,sorted(a[1]-c[1])[:3],sorted(c[1]-a[1])[:3]))
    return out,len(a[1])
J=[(f.split('-once.')[0],f.split('-once.')[1],lv) for f in sorted(os.listdir(D)) if '-once.' in f for lv in('22','19')]
tot=0
with cf.ThreadPoolExecutor(6) as e:
    for o,k in e.map(job,J):
        tot+=k; bad+=o
for b in bad: print(*b[:4]); [print('  -',x[-300:]) for x in b[4]]; [print('  +',x[-300:]) for x in b[5]]
print('groups',len(J),'key lines',tot,'different',len(bad))
