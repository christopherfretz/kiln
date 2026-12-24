"""friendscan.py <set>: friend declarations in the PREPROCESSED text of every unit: with an asm label; naming a specialization (name<..>( ) with any attribute"""
import sys,re
src=open('PROBES/count.py').read(); S=sys.argv[1]; sys.argv=['x','PROBES/fs-'+S,S]
exec(src[:src.index('T=collections.Counter()')])
K='PROBES/rel/kiln++'
TOK=re.compile(r'"(?:\\.|[^"\\\n])*"|\'(?:\\.|[^\'\\\n])*\'|[A-Za-z_]\w*|::|->|[^\s\w]')
def decls(t):
    for m in re.finditer(r'\bfriend\b',t):
        d=0; out=[]
        for k in TOK.finditer(t,m.start()):
            x=k.group()
            if x in '([': d+=1
            elif x in ')]': d-=1
            elif d<=0 and x in(';','{','='): break
            if d<0: break
            out.append(x)
            if len(out)>4000: break
        if out[1:2] and out[1] in('class','struct','union','typename','enum'): continue
        yield m.start(),out
ATT={'__attribute__','__attribute','asm','__asm__','__asm','__declspec'}
def isspec(o):
    # declarator name followed by <...> then ( , at paren depth 0, not operator
    d=0
    for i,x in enumerate(o):
        if x=='(':
            if d==0 and i and o[i-1]=='>' and 'operator' not in o[:i]: 
                j=i-1; a=0
                while j>=0:
                    if o[j]=='>': a+=1
                    if o[j]=='<': a-=1
                    if a==0: break
                    j-=1
                return j>0 and re.match(r'[A-Za-z_]\w*$',o[j-1]) and o[j-1] not in('decltype','template','noexcept')
            d+=1
        elif x==')': d-=1
    return False
def scan(u):
    n,a=u; r=subprocess.run([K,'-w','-E','-P',*[x for x in a if x not in('-c','-fsyntax-only')]],capture_output=True,text=True,timeout=600,preexec_fn=pre)
    if r.returncode: return n,None,{},{},{}
    c=0; lab={}; sp={}; spa={}
    for _,o in decls(r.stdout):
        c+=1; s=' '.join(o)[:300]
        if any(x in('asm','__asm__','__asm') for x in o): lab[s]=1
        if isspec(o):
            sp[s]=1
            if ATT&set(o) or '[ [' in ' '.join(o): spa[s]=1
    return n,c,lab,sp,spa
A=collections.Counter(); L=collections.Counter(); SP=collections.Counter(); SA=collections.Counter()
with cf.ThreadPoolExecutor(2) as ex:
    for n,c,lab,sp,spa in ex.map(scan,U):
        if c is None: A['MISSING']+=1; print(n,'MISSING'); continue
        A['units']+=1; A['friend functions']+=c; L.update(lab); SP.update(sp); SA.update(spa)
print(dict(A)); print('friend with an asm label (distinct, unit x)',len(L),sum(L.values())); [print('  L',v,k) for k,v in L.most_common(8)]
print('friend naming a specialization',len(SP),sum(SP.values())); [print('  S',v,k) for k,v in SP.most_common(6)]
print('  of them with an attribute',len(SA),sum(SA.values())); [print('  A',v,k) for k,v in SA.most_common(12)]
