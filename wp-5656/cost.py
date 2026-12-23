# cost.py <old> <new>: instructions:u (min of 3) and max RSS (min) for bench/oven, bench/frontend and the all-headers units, -fsyntax-only
import subprocess,sys,glob,re,os
old,new=sys.argv[1:3]; W='$B/worktrees/wp-5599'; H='$B/wp-5656-probes/hdr'
def m(k,a,cwd):
    best=[1e18,1e18,1e18]
    for _ in range(3):
        r=subprocess.run(['perf','stat','-x,','-e','instructions:u','/usr/bin/time','-f','RSS,%M,%U',k,*a],cwd=cwd,capture_output=True,text=True)
        i=int(re.search(r'^(\d+),,instructions',r.stderr,re.M)[1]); s=re.search(r'^RSS,(\d+),([\d.]+)',r.stderr,re.M)
        best=[min(best[0],i),min(best[1],int(s[1])),min(best[2],float(s[2]))]
    return best,r.returncode
def row(n,a,cwd):
    (a1,r1),(b1,r2)=m(old,a,cwd),m(new,a,cwd)
    print(f"{n:40} rc {r1}/{r2} instr {a1[0]/1e9:.3f}G -> {b1[0]/1e9:.3f}G ({100*(b1[0]/a1[0]-1):+.3f}%)  RSS {a1[1]/1024:.1f} -> {b1[1]/1024:.1f} MiB ({100*(b1[1]/a1[1]-1):+.2f}%)  user {a1[2]:.2f} -> {b1[2]:.2f} s",flush=True)
ONLY=set(open(sys.argv[3]).read().split()) if len(sys.argv)>3 else None
for f in sorted(glob.glob(W+'/bench/oven/*.cpp')+glob.glob(W+'/bench/frontend/*.cpp')):
    if ONLY and os.path.relpath(f,W+'/bench') not in ONLY: continue
    s=open(f).read(); std=re.search(r'//@ std: (\S+)',s); fl=re.search(r'//@ args: *(.*)',s)
    row(os.path.relpath(f,W+'/bench'),['-std='+(std[1] if std else 'c++20'),*(fl[1].split() if fl else []),'-fsyntax-only','-w',f],W)
for l in (() if ONLY else ('libstdc++','libc++')):
    for s in ('17','20','23'): row(f'all-headers {l} {s}',['-stdlib='+l,'-std=c++'+s,'-fsyntax-only','-w',f'{l}-{s}.cpp'],H)
