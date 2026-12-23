# cmpn2.py: once vs twice (same argument), file names normalised, on main and on the final build
import resource; resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
import subprocess,os,re,collections,concurrent.futures as cf
B={'main':'$B/bin/main-15068a2d8/kiln++','head':'final/kiln++'}; B={k:os.path.abspath(v) for k,v in B.items()}; D='matrix'
def keys(k,f,lv):
    std=re.search(r'\.(c\+\+\d\d)\.cpp$',f)[1]
    p=subprocess.run(['nice','-n','15',k,'--target=x86_64-unknown-linux-gnu','-std='+std,'-fsyntax-only','-fclang-compat='+lv,'-fkiln-written-ref-keys','-fkiln-dump-written-refs','-fno-crash-diagnostics']+(['-freflection'] if std=='c++26' else [])+[f],cwd=D,capture_output=True,text=True,timeout=300)
    bad=p.returncode not in(0,1) or 'check failed' in p.stderr
    return bad,frozenset(re.sub(r'-(once|twice)\.','.',l) for l in p.stdout.splitlines() if l.startswith('keys  key=') and ' place=' not in l and ' discarded-only=' not in l)
def job(t):
    b,s,lv=t; r={}
    for n,k in B.items():
        a,c=keys(k,f'{b}-once.{s}',lv),keys(k,f'{b}-twice.{s}',lv); r[n]=(a[0] or c[0],a[1]-c[1],c[1]-a[1])
    return t,r
J=[(f.split('-once.')[0],f.split('-once.')[1],lv) for f in sorted(os.listdir(D)) if '-once.' in f for lv in('22','19')]
C=collections.Counter(); K=collections.Counter(); ex={}
sh=lambda l: re.sub(r'@\d+:\d+','',re.sub(r'\(.*(?=#)','(..)',l[10:]))[:110]
with cf.ThreadPoolExecutor(6) as e:
    for t,r in e.map(job,J):
        m,h=r['main'],r['head']; d=bool(h[1] or h[2])
        c=('head stops' if h[0] else 'main stops' if m[0] else 'same difference as main' if h[1:]==m[1:] else 'other difference than main','differs' if d else 'no difference'); C[c]+=1
        if d and c[0]!='same difference as main':
            for sg,ls in(('-',h[1]),('+',h[2])):
                for l in ls: k=(c[0],sg,sh(l)); K[k]+=1; ex.setdefault(k,t)
for k,v in C.most_common(): print(v,*k)
for k,v in K.most_common(): print('  ',v,*k,'|',*ex[k])
