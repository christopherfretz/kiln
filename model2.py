# the same rule carrying values, for two attributed declarations: predicts f's definition in clang
import pickle,re
P,R=pickle.load(open('multi.pkl','rb'))
V={'weak':('weak',1),'secS':('sec','S'),'secT':('sec','T'),'c200':('ctor','200'),'c300':('ctor','300'),'hid':('vis','HIDDEN'),'prot':('vis','PROTECTED'),'asmL':('asm','L'),'asmM':('asm','M')}
def predict(seq,at):
    ns=ext=touch=None; D=None; used=False; j=0
    def merge(own,old,where):
        a=dict(old or {})
        for k,v in own.items():
            if k in('vis','asm') and k in a and a[k]!=v: raise ValueError
            if k=='asm' and k not in a and used: raise ValueError
            a[k]=v
        return a
    try:
        for k in seq:
            own={}
            if k not in 'PDU': kk,v=V[at[j]]; j+=1; own={kk:v}
            old=ns if ns is not None else ext
            if k in 'PA': ns=merge(own,old,k)
            elif k=='F':
                d=merge(own,old,k)
                if old is None: ns=d
            elif k in 'Bb' or k=='Ta':
                if k=='Ta':
                    merge(own,old,k)                         # the pattern is checked against the entity as well
                    if own.get('vis'): own={}                # visibility is not instantiated
                d=merge(own,old,k)
                if ext is None: ext=d
                if k=='B': used=True; touch=touch if touch is not None or D is not None else d
                if k=='Ta': used=True
            elif k=='Tu':
                if old is not None: merge(own,old,k)
            elif k=='U': used=True; touch=touch if touch is not None or D is not None else old
            elif k=='D': D=merge({},old,k); ns=D
    except ValueError: return 'rej'
    t=touch if touch is not None else D
    return (t.get('asm') or D.get('asm') if 0 else t.get('asm',''),'WEAK' if D.get('weak') else 'GLOBAL',D.get('vis','DEFAULT'),D.get('sec') or t.get('sec') or '.text',D.get('ctor',''))
ok=skip=0;bad=[]
for n,e in P:
    if not n.startswith('m.'): continue
    _,l,pr,s=n.split('.'); m=predict(s.split('-'),pr.split('+')); o=R[n,'c22'][0]
    if 'undeclared' in R[n,'c22'][1]: skip+=1; continue
    if o=='rej': r='rej'
    else:
        q=re.match(r'(\S+?):(\w+)/(\w+)/(\S+)(?: \.init_array\.(\d+))?',o); r=('' if q[1] in('f','_Z1fv') else q[1],q[2],q[3],q[4],q[5] or '')
    if m==r: ok+=1
    else: bad.append((n,m,r,(re.search('error: (.*)',R[n,'c22'][1]) or ['',''])[1]))
print('invalid programs left out',skip,'agree',ok,'differ',len(bad)); 
for b in bad[:60]: print(*b)
