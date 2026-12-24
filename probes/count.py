#!/usr/bin/env python3
"""Counts the variables that are plain over a list of units.
usage: count.py KILN++ LLVM_ROOT COMPILE_COMMANDS.json units.jsonl OUT.jsonl [jobs]
KILN++ is a build with count.patch applied (it prints PLAIN lines).  LLVM_ROOT holds llvm/, clang/, ...
Units not in the database are listed, not counted."""
import json,sys,os,re,shlex,subprocess,collections
from concurrent.futures import ThreadPoolExecutor
kiln,root,db,units,out=sys.argv[1:6]; jobs=int(sys.argv[6]) if len(sys.argv)>6 else 6
root=os.path.abspath(root)
cmds={os.path.relpath(c['file'] if os.path.isabs(c['file']) else os.path.join(c['directory'],c['file']),root):c for c in json.load(open(db))}
U=[json.loads(l) for l in open(units)]
def norm(n):
    n=re.sub(r"\((lambda|unnamed|anonymous)[^()]*\)",lambda m:'(lambda)' if m[1]=='lambda' else '('+m[1]+')',n)
    n=n.replace('(anonymous)','(anonymous namespace)')
    return re.sub(r'\s+','',n)
def run(u):
    c=cmds.get(u['file'])
    if not c: return dict(u,status='not in the database')
    a=c.get('arguments') or shlex.split(c['command'])
    b=[]; it=iter(a[1:])
    for x in it:
        if x=='-o': next(it); continue
        if x=='-c' or x.startswith(('-MF','-MT','-MD','-fdiagnostics-color')): 
            if x in('-MF','-MT'): next(it)
            continue
        b.append(x)
    r=subprocess.run(['timeout','900',kiln,*b,'-w','-fsyntax-only','-fkiln-static-init-facts',f"-fclang-compat={u.get('clang_level',19)}"],cwd=c['directory'],capture_output=True,text=True,errors='replace')
    V=[l.split('\t')[1:] for l in r.stderr.splitlines() if l.startswith('PLAIN\t')]
    err=[l for l in r.stderr.splitlines() if 'error:' in l][:2]
    return dict(u,status='ok' if r.returncode==0 else f'rc {r.returncode}',errors=err,vars=V)
def cls(chain):
    """The first node kind that is off the list, as a class."""
    if not chain: return ''
    pre=''
    while chain.startswith('['): chain=chain[1:chain.rindex(']')]; pre='read of a constant: '
    p=re.split(r'<(?=[A-Z])',chain); f=p[0]; rest=p[1:]
    wrap=lambda x: x.startswith(('InitListExpr','ParenExpr','ImplicitCastExpr(ArrayToPointerDecay','ImplicitCastExpr(NoOp','ExprWithCleanups','ConstantExpr'))
    if f.startswith('StringLiteral'):
        t='string literal' if all(map(wrap,rest)) else 'string literal inside another form ('+next(x for x in rest if not wrap(x))+')'
        return pre+t+(' in an array or class' if any(x.startswith('InitListExpr') for x in rest) else '')
    if f.startswith('FloatingLiteral'):
        ok=lambda x: wrap(x) or x=='UnaryOperator(Minus)'
        return pre+('finite floating literal, no arithmetic' if all(map(ok,rest)) else 'floating literal with arithmetic or conversion')
    if f.startswith('ImplicitCastExpr(IntegralCast'):
        return pre+('modular conversion to an unsigned type' if 'unsigned' in f else 'narrowing conversion to a signed type')
    if f.startswith(('CXXConstructExpr','CXXTemporaryObjectExpr')):
        return pre+'constructor of '+re.sub(r'<.*','<...>',f[f.index('(')+1:-1] if f.endswith(')') else f)+(' in an array or class' if any(x.startswith('InitListExpr') for x in rest) else '')
    return pre+f
R=list(ThreadPoolExecutor(jobs).map(run,U))
with open(out,'w') as f:
    for r in R: print(json.dumps(r),file=f)
S=collections.Counter(r['status'] for r in R); print('units:',dict(S))
ok=[r for r in R if r['status']=='ok']
listed=collections.Counter(); full=0; missing=[]; bad=[]
for r in ok:
    by=collections.defaultdict(list)
    for k,i,w,c,n in r['vars']: by[norm(n)].append((k,i,w,c))
    allyes=True
    for v in r['variables']:
        m=by.get(norm(v))
        if not m: missing.append((r['file'],v)); allyes=False; continue
        x=next((y for y in m if y[2]!='yes'),m[0])
        listed[x[2] if x[2]!='other' else 'other: '+cls(x[3])]+=1
        if x[2]!='yes': allyes=False; bad.append((r['file'],v,x))
    full+=allyes
print(f'units where every listed variable is plain: {full} of {len(ok)}')
print('listed variables:',dict(listed.most_common()))
print(f'listed variables not found by name: {len(missing)}')
for m in missing[:20]: print('   ',*m)
for b in bad[:40]: print('  not plain:',*b)
for kind,label in (('inst','instantiated static members and variable templates'),('ilocal','static locals of instantiations'),('ord','ordinary variables')):
    w=collections.Counter(); o=collections.Counter(); us=collections.defaultdict(set); names=collections.defaultdict(set)
    for r in ok:
        for k,i,x,c,n in r['vars']:
            if k!=kind: continue
            w[(x,i)]+=1
            if x=='other': g=cls(c); o[g]+=1; us[g].add(r['file']); names[g].add(n)
    print(f'\n{label}: {sum(w.values())}'); 
    for (x,i),n in w.most_common(): print(f'   {x:28}{i:14}{n}')
    print('   other, by the first node kind (variables, units, distinct names):')
    for g,n in o.most_common(45): print(f'      {n:7} {len(us[g]):5} {len(names[g]):5}  {g}')
def bare(n):
    """The name without template arguments."""
    o='';d=0;i=0
    while i<len(n):
        if n.startswith('operator',i): o+=n[i:]; break
        if n[i]=='<': d+=1
        elif n[i]=='>': d-=1
        elif d==0: o+=n[i]
        i+=1
    return o
G=collections.defaultdict(lambda: collections.defaultdict(lambda:[0,set(),set()]))
for r in ok:
    for k,i,x,c,n in r['vars']:
        if k=='ord' or x=='yes': continue
        g=G[f"{x} | {i} | {cls(c) if x=='other' else c.split('<')[0]} | {'static member or variable template' if k=='inst' else 'static local of an instantiation'}"][bare(n)]
        g[0]+=1; g[1].add(r['file']); g[2].add(n)
with open(out+'.names.txt','w') as f:
    for g,m in sorted(G.items(),key=lambda x:-len(x[1])):
        print(f'# {g}: {len(m)} templates',file=f)
        for n,(c,u,full) in sorted(m.items(),key=lambda x:-x[1][0]): print(f'  {n}\t{len(full)} instantiations\t{len(u)} units\te.g. {min(full,key=len)}\t{min(u)}',file=f)
print(f'\nnames of instantiated variables that are not plain: {sum(len(m) for m in G.values())} templates in {len(G)} groups ({out}.names.txt)')
A=sum(any(k=='inst' and x!='yes' and i!='not-evaluated' for k,i,x,c,n in r['vars']) for r in ok)
B=sum(any(k=='inst' and x!='yes' for k,i,x,c,n in r['vars']) and any(k=='ord' and x!='yes' for k,i,x,c,n in r['vars']) for r in ok)
print(f'\nunits with an instantiated variable that is not plain: {A}')
print(f'units with that and an ordinary variable that is not plain: {B}')
