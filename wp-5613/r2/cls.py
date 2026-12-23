# cls.py <log> <dir>: for every reported (program, level, mode): main's result there
import sys,re,subprocess,os,collections,concurrent.futures as cf
M='$B/bin/main-15068a2d8/kiln++'; K=['-fkiln-written-ref-keys']; W=['-fkiln-dump-written-refs']; md={'dump':W,'keys':K,'both':K+W,'verify':K+W,'off':[]}
J=[l.split()[:4] for l in open(sys.argv[1]) if re.match(r'[A-Z-]+ \S+\.cpp L',l)]
def run(j):
    k,f,l,m=j; std=re.search(r'\.(c\+\+\d\d)\.cpp$',f)[1]; e=dict(os.environ); 
    if m=='verify': e['KILN_VERIFY_WRITTEN_REFS']='1'
    p=subprocess.run(['bash','-c','ulimit -c 0 -v 8388608; exec nice -n 15 "$@"','x',M,'--target=x86_64-unknown-linux-gnu','-std='+std,'-fsyntax-only','-fclang-compat='+l[1:]]+(['-freflection'] if std=='c++26' else [])+md[m]+[f],cwd=sys.argv[2],env=e,capture_output=True,text=True,timeout=120)
    x=re.search(r'internal check failed.*?: (.*)',p.stderr); return j,('main overflow' if p.returncode in(134,-6) else 'main rc=%d %s'%(p.returncode,re.sub(r'\d+','N',x[1])[:60] if x else ''))
c=collections.Counter()
with cf.ThreadPoolExecutor(6) as ex:
    for j,r in ex.map(run,J):
        c[r]+=1
        if r=='main rc=0 ': print(j)
for k,v in c.most_common(): print(v,k)
