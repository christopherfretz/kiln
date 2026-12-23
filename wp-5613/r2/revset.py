# which programs of a set stop (crash, failed check) or change their dump with a clause reverted
import subprocess,sys,os
from concurrent.futures import ThreadPoolExecutor
K='$B/wp-5613-probes/r2/binF/kiln++'; os.chdir('$B/wp-5613-probes/r2')
fs=[f'{d}/{f}' for d in ('heads','places','between','arms') for f in sorted(os.listdir(d)) if f.endswith('.cpp')]
def run(f,l):
    std='c++26' if 'c++26' in f else 'c++20'
    p=subprocess.run([K,'-std='+std,'-fsyntax-only','-fkiln-written-ref-keys','-fkiln-dump-written-refs']+(['-freflection'] if std=='c++26' else [])+[f],capture_output=True,env={'KREV':l,'PATH':os.environ['PATH']})
    return p.returncode,b'internal check failed' in p.stderr or b'panicked' in p.stderr,p.stdout
with ThreadPoolExecutor(8) as e:
    base=list(e.map(lambda f:run(f,''),fs))
    for l in sys.argv[1]:
        r=list(e.map(lambda f:run(f,l),fs)); 
        cr=[f for f,b,x in zip(fs,base,r) if x[0] not in(0,1) and b[0] in (0,1)]; ck=[f for f,b,x in zip(fs,base,r) if x[1] and not b[1] and x[0] in (0,1)]; d=[f for f,b,x in zip(fs,base,r) if x[2]!=b[2]]
        print(l,'of',len(fs),'crash',len(cr),cr[:3],'check',len(ck),ck[:3],'dump',len(d),d[:3],flush=True)
