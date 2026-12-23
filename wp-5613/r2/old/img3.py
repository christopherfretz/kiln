# img3.py: grid of requirement forms x wrappers x places; which units get an image, and do main's images read by head equal head's replay
import os,re,sys,itertools,concurrent.futures as cf,subprocess,shutil
R='$B/wp-5613-probes/r2/old/img3'; BIN='$B/wp-5613-probes/r2/old/bin'
REQ={'dtor':'dv<T *>()->T::nope::~nope();','dtor2':'dv<T *>()->~T();','dtor3':'dv<T &>().T::~nope();','ptype':'typename T::nope;','qual':'T::nope;','memb':'dv<T &>().nope;','call':'dv<T &>().nope();','un':'nope(dv<T>());','tmpl':'typename T::template nope<int>;','op':'dv<T &>().operator nope();','conv':'dv<T &>().operator int();','nest':'requires T::nope;','ret':'{ dv<T &>().nope } -> Same;','okmemb':'dv<T &>().size;','new':'new typename T::nope;','using':'typename T::nope::x;'}
WR={'bc':'BC<!requires {{ {} }}>','bcp':'BC<requires {{ {} }}>','arr':'decltype(sizeof(int[!requires {{ {} }} ? 1 : -1]))','cond':'Cond<!requires {{ {} }}, int>','nox':'BC<noexcept(BC<!requires {{ {} }}>{{}})>'}
PL={'alias':('template <class T> using al = %s;','sizeof(al<S>)'),'default':('template <class T, class U = %s> struct A { int x; };','sizeof(A<S>)'),'partial':('template <class T, class U> struct P { int v; };\ntemplate <class T> struct P<T, %s> { char v; };','sizeof(P<S, BC<true>>)'),
'nttp':('template <class T, typename %s::type N = 1> struct A { int x; };','sizeof(A<S>)'),'fn':('template <class T> constexpr auto f(T t) -> %s { return {}; }\nconstexpr int f(...) { return 0; }','sizeof(f(S{}))'),'req':('template <class T, class U> requires (sizeof(%s) != 0) struct Q { int x; };','sizeof(Q<S, S>)')}
PRE='template <class T> T dv();\nstruct S { int size; };\ntemplate <class T> concept Same = sizeof(T) != 0;\ntemplate <bool B> struct BC { using type = int; };\ntemplate <bool B, class T> struct CondI { using type = T; };\ntemplate <bool B, class T> using Cond = typename CondI<B, T>::type;\n'
for k in('head','m30','m15'):
    os.makedirs(f'{R}/{k}',exist_ok=True)
def go(k,d,a):
    p=subprocess.run(['bash','-c','ulimit -c 0 -v 8388608; exec timeout 60 nice -n 15 "$@"','x',f'{BIN}/{k}','--driver-mode=g++','--target=x86_64-unknown-linux-gnu','-fno-crash-diagnostics']+a,cwd=d,capture_output=True,text=True); return p
def job(t):
    r,w,p=t; h,u=PL[p]; d=f'{R}/{r}.{w}.{p}'; os.makedirs(d,exist_ok=True)
    src=PRE+h%WR[w].format(REQ[r])+f'\ninline int use() {{ return {u}; }}\n'
    exp=''.join('export '+l+'\n' if re.match('struct|template|inline|constexpr',l) and not re.match(r'template <class T> struct P<',l) else l+'\n' for l in src.splitlines())
    open(d+'/m.cppm','w').write('export module m;\n'+exp); open(d+'/i.cpp','w').write(f'import m;\nint main() {{ return use() + {u}; }}\n'); out=[]
    on=['-std=c++26','-fclang-compat=22','-fkiln-written-refs','-fkiln-written-ref-keys']
    for k in('head','m30'):
        a=go(k,d,on+['-v','-fkiln-bmi-image','--precompile','m.cppm','-o',k+'.pcm']); g=re.search(r'with a declaration image of \d+|no declaration image: [^)\n]*',a.stderr)
        if a.returncode or not g: out.append((t,k,'writer rc=%d %s'%(a.returncode,(re.findall(r'(?:error|check failed)[^\n]*',a.stderr) or [''])[0][:90]))); continue
        if g[0].startswith('no'): out.append((t,k,g[0][:90])); continue
        D=on+['-fsyntax-only','-fkiln-dump-written-refs',f'-fmodule-file=m={k}.pcm','i.cpp']; im=go('head',d,D+['-fkiln-bmi-image']); rp=go('head',d,D+['-fno-kiln-bmi-image'])
        f=lambda s:{l for l in s.splitlines() if ' discarded-only=' not in l}; A,B=f(rp.stdout),f(im.stdout)
        out.append((t,k,'IMAGE rc=%d/%d '%(im.returncode,rp.returncode)+('EQUAL' if A==B and im.returncode==rp.returncode else 'DIFFERENT'),sorted(A-B),sorted(B-A),im.stderr[-300:]))
    return out
import collections; c=collections.Counter()
with cf.ThreadPoolExecutor(8) as e:
    for o in e.map(job,itertools.product(REQ,WR,PL)):
        for x in o:
            c[x[1],x[2]]+=1
            if 'IMAGE' in x[2] : print(*x[0],x[1],x[2]); [print('    replay',l[:180]) for l in (x[3] if 'DIFF' in x[2] else [])]; [print('    image ',l[:180]) for l in (x[4] if 'DIFF' in x[2] else [])]
for k,v in c.most_common(): print(v,*k)
