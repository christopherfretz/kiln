# ircmp7.py <main> <new> <list> <out>: records off, IR and diagnostics; the test's own std (none: C++26) and arguments, placeholders filled
import sys,re,subprocess,os,collections,concurrent.futures as cf
B,N,L,O=sys.argv[1:5]; R='$B/wp-5613-probes/r2/maintree'
open('$B/wp-5613-probes/r2/ircmp7.pid','w').write(str(os.getpid()))
def parse(f):
    s=open(R+'/'+f,errors='replace').read(); std=None; a=[]
    for m in re.finditer(r'^//@ (std|args|flags): *(.*)',s,re.M):
        if m[1]=='std': std=std or re.split(r'[, ]',m[2])[0]
        else: a+=m[2].replace('%{test_dir}',os.path.dirname(f)).replace('%{gcc_toolchain}','$B/gcc16/usr/local').replace('%{libcxx_modules}','/usr/lib/llvm-22/share/libc++/v1').split()
    return std or 'c++26',[x for x in a if not re.match(r'-fkiln-(written|dump)',x)]
def norm(b): return re.sub(rb'$T/([\w.-]+)-[0-9a-f]{6}\.(ii|sh)',rb'\1.\2',re.sub(rb'1\.4\.0 \([0-9a-f]{12}\)',b'1.4.0',re.sub(rb'$B/[\w./+-]*/resource\b',b'RES',b)))
def run(k,f,lv,a,std,args):
    p=subprocess.run(['bash','-c','ulimit -c 0 -v 8388608; exec timeout 900 nice -n 15 "$@"','x',k,'--target='+a,'-std='+std]+args+['-fclang-compat='+lv,'-S','-emit-llvm','-o','-',f],cwd=R,stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
    return p.returncode,p.stdout
def one(f):
    if not os.path.exists(R+'/'+f): return [('NOFILE','-','-',0,0,f)]
    std,args=parse(f); r=[]
    for lv in('22','19'):
        for a in('x86_64-unknown-linux-gnu','aarch64-unknown-linux-gnu'):
            x,y=run(B,f,lv,a,std,args),run(N,f,lv,a,std,args)
            r.append(('same' if x==y else 'names' if (x[0],norm(x[1]))==(y[0],norm(y[1])) else 'DIFF',lv,a,x[0],y[0],f))
    return r
c=collections.Counter()
with open(O,'w') as o, cf.ThreadPoolExecutor(4) as ex:
    for r in ex.map(one,open(L).read().split()):
        for t in r: print(*t,file=o,flush=True); c[t[0],t[3],t[4]]+=1
for k,v in sorted(c.items(),key=str): print(v,*k)
