"""re-run every ON/MAIN difference of ident.corpus.diff with the two builds' compiled-in resource directories mapped to one name"""
import re,sys
sys.argv=['x','$B/bin/main-15068a2d8/kiln++','$B/wp-5604-probes/bin3/kiln++','/dev/null']
src=open('ident.py').read().split('def job(')[0].replace("o=o.replace(os.path.dirname(k).encode(),b'KILN')","o=o.replace(os.path.dirname(k).encode(),b'KILN').replace(b'$B/worktrees/main-base/resource',b'RES').replace(b'$B/worktrees/wp-5604/resource',b'RES'); o=re.sub(rb'$T/[\\w.-]+-[0-9a-f]{6}',b'TMP',o); o=re.sub(rb'kiln 1\\.4\\.0 \\([0-9a-f]+\\)',b'VER',o)")
exec(src)
U={n:(a,c) for n,a,c in units()}
n=bad=0; seen=set()
for l in open('ident.corpus.diff'):
    k,rn,u=l.split()
    if (rn,u) in seen: continue
    seen.add((rn,u))
    a,c=U[u]; n+=1
    m,o,f=run(MAIN,RUNS[rn]+a,c,0),run(PROTO,RUNS[rn]+a,c,0),run(PROTO,RUNS[rn]+a,c,1)
    if m!=o or o!=f: bad+=1; print('STILL',rn,u,m[1:],o[1:])
print('rechecked',n,'still different',bad)
