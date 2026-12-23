P='$B/wp-5606-probes/'
def tsv(f): return {l.split('\t')[0]:l.rstrip('\n').split('\t')[1:] for l in open(P+f)}
M=tsv('main.tsv'); M.pop('program'); D=tsv('tog.d.tsv'); DP=tsv('tog.dp.tsv'); F=tsv('tog.rdpl.tsv')
ir={l.split()[0]:l.split()[1] for l in open(P+'ir/main22.verdict')}; fir={l.split()[0]:l.split()[1] for l in open(P+'ir/tog.rdpl22.verdict')}
def c(x): return 'reject' if x.startswith('E:') else x
def irw(a,n): return {'same':'same','DIFF':'differs','norun':'-'}.get(a.get(n,'norun'))
order=[l.strip() for l in open(P+'order.txt') if l.strip()]
tab='program              clang22 clang19 g++14.2 kiln@22 kiln@19 | IR=clang22? | with d / dp / rdpl | IR with rdpl\n'
for n in order:
    r=M[n]; w='  <-- wrong' if c(r[3])!=c(r[0]) else ''
    tab+=f"{n:20} {c(r[0]):7} {c(r[1]):7} {c(r[2]):7} {c(r[3]):7} {c(r[4]):7} | {irw(ir,n):11} | {c(D[n][3])} / {c(DP[n][3])} / {c(F[n][3])} | {irw(fir,n)}{w}\n"
src=''.join(f"// ==== {n}\n{open(P+'p/'+n+'.cpp').read().rstrip()}\n" for n in order)
dup=''.join(f"// ==== {n}\n{open(P+'dup/'+n+'.cpp').read().rstrip()}\n" for n in ['one','order2','ptr','static','targ1'])
cl=''
for v,t in (('au','automatic const int'),):
    for i in ('before','after'):
        for f in ('d.h','m.cpp'): cl+=f"// ==== {v}/{i}/{f}\n{open(P+'coord/wp5606/'+v+'/'+i+'/'+f).read().rstrip()}\n"
body=open(P+'report.in').read()
import subprocess
s=subprocess.run(['python3','-I',P+'sum.py'],capture_output=True,text=True).stdout
cnt='\n'.join(l.split(' | consts')[0] for l in s.splitlines() if '@22' in l)
open(P+'REPORT.md','w').write(body.replace('@@TAB@@',tab.rstrip()).replace('@@SRC@@',src.rstrip()).replace('@@DUP@@',dup.rstrip()).replace('@@CLIENT@@',cl.rstrip()).replace('@@COUNT@@',cnt))
print(tab)
wrong=[n for n in order if c(M[n][3])!=c(M[n][0])]; fixed=[n for n in wrong if c(F[n][3])==c(M[n][0])]
print(len(order),'programs',len(wrong),'wrong',len(fixed),'fixed by rdpl; not:',[n for n in wrong if n not in fixed])
print('newly wrong under rdpl',[n for n in order if n not in wrong and c(F[n][3])!=c(M[n][0])])
print('fixed by d alone',[n for n in wrong if c(D[n][3])==c(M[n][0])].__len__(),'dp',len([n for n in wrong if c(DP[n][3])==c(M[n][0])]))
print('@19 differs from @22:',[n for n in order if M[n][3]!=M[n][4]], 'clang19!=22',[n for n in order if c(M[n][0])!=c(M[n][1])])
