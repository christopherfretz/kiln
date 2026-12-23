# for the units of img4 with an image: main's and head's own textual replays compared; which requirement forms never get one
import re,subprocess,concurrent.futures as cf,collections
R='$B/wp-5613-probes/r2/old'; J=sorted({tuple(l.split()[:3]) for l in open(R+'/img4.log') if ' IMAGE ' in l and not l[0].isdigit()})
def go(k,t):
    p=subprocess.run(['bash','-c','ulimit -c 0 -v 8388608; exec timeout 60 nice -n 15 "$@"','x',f'{R}/bin/{k}','--driver-mode=g++','--target=x86_64-unknown-linux-gnu','-fno-crash-diagnostics','-std=c++26','-fclang-compat=22','-fkiln-written-refs','-fkiln-written-ref-keys','-fsyntax-only','-fkiln-dump-written-refs','-fno-kiln-bmi-image',f'-fmodule-file=m={k}.pcm','i.cpp'],cwd=f'{R}/img4/'+'.'.join(t),capture_output=True,text=True); return p.returncode,p.stdout
def job(t): return t,go('head',t)==go('m30',t),sum(' rows=' in l for l in go('head',t)[1].splitlines())
c=collections.Counter()
with cf.ThreadPoolExecutor(8) as e:
    for t,s,k in e.map(job,J): c['same' if s else 'differ']+=1; c['with keys']+=k>0
print(len(J),dict(c)); print('forms with an image:',sorted({t[0] for t in J}))
