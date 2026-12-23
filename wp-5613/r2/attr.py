import re,sys,glob,os
D='$B/wp-5613-probes/r2/cens/'
def load(p):
    r={}; k=''
    for l in open(p):
        l=l.rstrip(); 
        if l.startswith('kind='): k=l.split()[0][5:]+' '
        elif not l.startswith('  '): k=''
        m=re.match(r'^(\S[^:=]*): +(.*)$',l) or re.match(r'^  (unaccounted by \w+|not-reached by reason): +(.*)$',l)
        if l.startswith('  misses=') or l.startswith('  kind='): continue
        if m: head,body=m[1],m[2]
        else: head,body='',l
        for t in re.finditer(r'([\w:-]+)[= ](\d+)',body): r[(k+head+' '+t[1]).strip()]=int(t[2])
    return r
ts=[t for t in sys.argv[1:]]; M=load(D+'mainM.txt'); N=load('$B/worktrees/wp-5613/tests/written_refs_census/conformance-written-refs.txt'); L={t:load(D+t+'.txt') for t in ts}
for k in sorted(set(M)|set(N)):
    d=N.get(k,0)-M.get(k,0)
    if d: 
        c={t:L[t].get(k,0) for t in ts if L[t].get(k,0)}; print(f'{k}: {M.get(k,0)} -> {N.get(k,0)} (+{d})',c,'' if sum(c.values())==d else '*** SUM %d'%sum(c.values()))
