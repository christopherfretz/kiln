# adddiag.py <file> <with notes 0|1> [args]: inserts the clang 22 diagnostics as //@ diag lines after the last directive
import sys,re,subprocess,shlex
f,notes=sys.argv[1],sys.argv[2]=='1'; L=[l for l in open(f).read().split('\n') if not l.startswith('//@ diag:')]
std=next(l.split(':')[1].strip() for l in L if l.startswith('//@ std')); a=[x for l in L if l.startswith('//@ args') for x in shlex.split(l.split(':',1)[1])]
open(f,'w').write('\n'.join(L))
def run(v):
    e=subprocess.run(['clang++-'+v,'-std='+std,*a,'-fsyntax-only',f],capture_output=True,text=True).stderr
    return re.findall(r'^(?:[^\s:]+:(\d+):(\d+): )?(fatal error|error|warning|note): (.*?)(?: \[-W.*\])?$',e,re.M)
d,d19=run('22'),run('19'); print('19==22',d==d19)
d=[x for x in d if x[0]]; d=[x for x in d if notes or x[2]!='note']
last=max(i for i,l in enumerate(L) if l.startswith('//@'))
n=len(d); out=[]
for l,c,s,m in d:
    s='fatal' if s.startswith('fatal') else s
    w=f'{int(l)+(n if int(l)>last else 0)}:{c} ' if l else ''
    out.append(f'//@ diag: {w}{s} "'+m.replace('"','\\"')+'"')
L[last+1:last+1]=out; open(f,'w').write('\n'.join(L)); print('\n'.join(out))
