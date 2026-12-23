import re
N=open('d21.txt').read().split(); O='txt21/'
C=[(l,s) for l in(22,19) for s in('c++20','c++23')]
def t(n,c,l,s): return [re.sub(r'^[^:]*:\d+:\d+: ','',x) for x in open(f'{O}{n}.{c}.{l}.{s}.txt').read().splitlines()]
def rc(n,c): 
    v={open(f'{O}{n}.{c}.{l}.{s}.rc').read().strip()=='0' for l,s in C}; assert len(v)==1; return 'accept' if v.pop() else 'reject'
def one(n,c):
    v={tuple(t(n,c,l,s)) for l,s in C}; assert len(v)==1; return list(v.pop())
what={'none_friend':'friend, no `P` at all','ambig_member_friend':'friend, member and friend `P` ambiguous','deleted_hidden':'friend, friend `P` deleted','deleted_member':'friend, member `P` deleted','ct_deleted':'friend in a class template, member `P` deleted','booltype_nonmember':'member, `P` returns a class convertible to `bool`','struct_nonmember':'member, `P` returns another class','void_nonmember':'member, `P` returns `void`'}
def reason(x):
    r={re.sub(r".*implicitly deleted because (it )?",'',y) for y in x if 'implicitly deleted because' in y}
    assert len(r)<=1; return r.pop() if r else None
def cell(n,c):
    x=one(n,c); r=reason(x)
    if r: 
        r=r.replace("there is no viable","no viable").replace('this non-rewritten comparison function would be the best match for the comparison','"non-rewritten comparison function would be the best match"')
        return 'deleted: '+r
    e=[y for y in x if y.startswith('error: ') or y.startswith('warning: ')]
    if not e: return 'no diagnostic'
    y=re.sub(r'^error: ','',e[0]); ex=[z for z in x if 'while rewriting' in z or 'not viable' in z]
    if y.startswith('overload resolution'): return 'deleted, no reason given'
    y=re.sub(r"warning: result of comparison of constant 0 with expression of type 'bool' (is always \w+) \[(-W[\w-]+)\]",r"accepted; `\2`: \1",y)
    if ex: y+='; note: '+re.sub(r'^note: ','',ex[0]).replace(" for 1st argument",'')
    return y
print('| program | main | this branch | clang 22 and 19 | verdict: main, branch, clang |\n|---|---|---|---|---|')
same=0;k=0
order=['none_friend','ambig_member_friend','deleted_hidden','deleted_member','ct_deleted','booltype_nonmember','struct_nonmember','void_nonmember']
for w in order:
  for op,p,sy in(('ne','==','!='),('lt','<=>','<'),('ge','<=>','>=')):
    m=[n for n in N if n.split('_')[1]==op and n.split('_',2)[2]==w]
    if not m: continue
    n=m[0]; k+=1; a,b=one(n,'main'),one(n,'head'); s=a==b; same+=s; v=[rc(n,c) for c in('main','head','clang')]; assert v[1]==v[2]
    print(f"| `{sy}` {what[w].replace('P',p)} | {cell(n,'main')} | {'**unchanged**' if s else cell(n,'head')} | {cell(n,'clang')} | {', '.join(v)} |")
assert k==21 and same==6
