# ircmp5.py <new kiln++> <file list> <out>: records off, IR and diagnostics, main against new; exit codes recorded
import sys,re,subprocess,os,collections,concurrent.futures as cf
B='$B/bin/main-15068a2d8/kiln++'; N,L,O=sys.argv[1:4]
open('$B/wp-5613-probes/r2/ircmp5.pid','w').write(str(os.getpid()))
def run(k,f,lv,a,std,args):
    p=subprocess.run(['bash','-c','ulimit -c 0 -v 8388608; exec timeout 900 nice -n 15 "$@"','x',k,'--target='+a,'-std='+std,'-fclang-compat='+lv]+args+['-S','-emit-llvm','-o','-',os.path.basename(f)],cwd=os.path.dirname(f),stdout=subprocess.PIPE,stderr=subprocess.STDOUT)
    return p.returncode,re.sub(rb'$B/[\w./+-]*/resource/',b'RES/',p.stdout)
def one(f):
    s=open(f,errors='replace').read(); m=re.search(r'^//@ std: *(\S+)',s,re.M); std=m[1] if m else 'c++26'
    args=[re.sub(r'%\{?[a-z_]*\}?','',x) for l in re.findall(r'^//@ args: *(.*)',s,re.M) for x in l.split() if not re.match(r'-fkiln-(written|dump)',x)]
    r=[]
    for lv in('22','19'):
        for a in('x86_64-unknown-linux-gnu','aarch64-unknown-linux-gnu'):
            x,y=run(B,f,lv,a,std,args),run(N,f,lv,a,std,args); r.append(('same' if x==y else 'DIFF',lv,a,x[0],y[0],f))
    return r
c=collections.Counter()
with open(O,'w') as o, cf.ThreadPoolExecutor(4) as ex:
    for r in ex.map(one,open(L).read().split()):
        for t in r: print(*t,file=o,flush=True); c[t[0],t[3],t[4]]+=1
for k,v in sorted(c.items(),key=str): print(v,*k)
