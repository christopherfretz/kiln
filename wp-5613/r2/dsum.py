import sys,re,glob,os,collections
D=sys.argv[1]; R=collections.Counter(); per={}
def norm(s): return re.sub(r'$T/([\w-]+)-[0-9a-f]{6}\.',r'$T/\1.',re.sub(r'kiln 1.4.0 \(\w+\)','kiln 1.4.0',re.sub(r'$B/worktrees/[\w-]+/','<tree>/',s)))
for a in sorted(glob.glob(D+'/*.A')):
    x=norm(open(a,errors='replace').read()); y=norm(open(a[:-2]+'.B',errors='replace').read()); n=os.path.basename(a)[:-2]
    if x==y: R['only the resource path']+=1; continue
    f=re.sub(r'\.(22|19)\.(dump|both)$','',n).replace('tests_conformance_',''); per.setdefault(f,{})[n.split('.',-1)[-2]+'.'+n.split('.')[-1]]=(x.splitlines(),y.splitlines())
print(R, len(per),'files')
import difflib
for f,v in per.items():
    print('##',f,sorted(v))
    k=sorted(v)[-1]; x,y=v[k]
    if len(sys.argv)>2:
        for l in difflib.unified_diff(x,y,lineterm='',n=0):
            if l[0] in '+-' and l[:3] not in('+++','---'): print('   ',re.sub(r'type-parameter-0-0','T',l)[:260])
