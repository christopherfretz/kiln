import re,subprocess
P='$B/wp-5610-probes/'
std='c++20'
def logs(l,n,s='c++20'):
    r=[]
    for x in open(f'{P}out/{l}.{s}/{n}.log',errors='replace'):
        m=re.match(r'\S*?\.cpp:(\d+:\d+: .*)',x)
        if m: r.append(m[1].rstrip())
    return r
def load(l,s,x): return dict(a.split() for a in open(f'{P}out/{l}.{s}.{x}'))
out=[]
labs='cl22 cl19 gcc main22 main19 f1_22 f1_19 f2_22 f2_19'.split()
rows=[l.split()[1] for l in open(P+'rowsc.txt')]
T={s:[load(l,s,'c') for l in labs] for s in('c++20','c++23')}
G={}; order=[]
for n in rows:
    m=re.match(r'(d\d+)_(ne|lt|ge)_(.*)',n)
    k,op=(m[1]+'_'+m[3],m[2]) if m else (n,'-')
    v=tuple(t[n] for t in T['c++20'])+(('same' if [t[n] for t in T['c++23']]==[t[n] for t in T['c++20']] else 'C++23: '+' '.join(t[n] for t in T['c++23'])),
        'same' if logs('cl22',n)==logs('f1_22',n) and logs('cl19',n)==logs('f1_19',n) and logs('cl22',n,'c++23')==logs('f1_22',n,'c++23') and logs('cl19',n,'c++23')==logs('f1_19',n,'c++23') else 'DIFFERS')
    if k not in G: G[k]={}; order.append(k)
    G[k].setdefault(v,[]).append(op)
print(f'{"row":32}'+' '.join(f'{l:>6}' for l in labs)+'  text  ops')
for k in order:
    for v,o in G[k].items(): print(f'{k:32}'+' '.join(f'{x:>6}' for x in v[:9])+f'  {v[10]:7} '+' '.join(o)+('' if v[9]=='same' else '   ['+v[9]+']'))
