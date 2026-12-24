# clang's rule as a program: predicts "reaches" for every grid cell; model.py <pkl> <lang>
import pickle,sys,re
from gen import ORD,POS
from eff import eff
class Decl:
    def __init__(s,own,old,recent,kind):
        s.old=old; s.own=own
        s.inh=own or bool(old and old.inh)                         # Old = what redeclaration lookup found
        s.rec=own or bool(recent and recent.rec)                   # used/retain: the chain's most recent declaration
def cell(attr,seq,kind,c):
    """does the definition's object show the attribute? returns '+','.','R'"""
    ns=None; ext=None; recent=None; touch=None; D=None; late=[]; err=False; used=False
    def dcl(own,block,encl=None,friend=False):
        nonlocal ns,ext,recent
        old=encl or ns or ext                                      # one of an enclosing block, else namespace scope, else the FIRST block-scope declaration
        d=Decl(own,old,recent,None); recent=d
        if block: ext=ext or d
        elif not(friend and old): ns=d                             # a friend with a previous declaration is not entered in the scope
        return d
    def use(d):
        nonlocal touch,used
        used=True
        if touch is None and D is None: touch=d
    for k in seq:
        if k in('P','A'):
            if k=='A' and attr=='asm' and used and not(ns or ext).inh: err=True
            dcl(k=='A',False)
        elif k in('F','Fp','Fx','Fi'):
            if k in('Fx','Fi') and attr=='hidden': k='Fp'               # `visibility` is not instantiated from a pattern
            if k!='Fp' and attr=='asm' and used and not (ns or ext).inh: err=True
            dcl(k!='Fp',False,None,True)
        elif k=='Fl':
            if attr=='asm' and used and not(ns or ext).inh: err=True
            d=dcl(False,True); dcl(True,False,d,True)
        elif k=='D':
            D=dcl(False,False)
            if touch is None: touch=D
        elif k=='U': use(ns or ext)
        elif k=='C': use(dcl(False,True))
        elif k in('B','N','BP','Ts','b','Bi','M','La'):
            if attr=='asm' and used and not(ns or ext).inh: err=True
            d=dcl(True,True)
            if k=='BP': d=dcl(False,True,d)
            if k in('B','N','BP','Ts'): use(d)
            elif k=='La' or k=='Bi' or k=='M': used=True
        elif k=='PB':
            if attr=='asm' and used and not(ns or ext).inh: err=True
            d=dcl(False,True); d2=dcl(True,True,d); used=True
            use(d)
        elif k=='Tx' or k=='Mx':                                    # explicit instantiation: made and emitted at once
            if attr=='asm' and used and not (ns or ext).inh: err=True
            use(dcl(attr!='hidden',True))
        elif k in('Ta','Gi'):
            if attr=='asm' and used and not (ns or ext).inh: err=True
            dcl(attr!='hidden',True); used=True
        elif k!='Fu' and (ns or ext):                               # a pattern's declaration: in the chain, never found by lookup
            if attr=='asm' and used and not(ns or ext).inh: err=True
            recent=Decl(True,ns or ext,recent,None)
        elif attr=='asm' and used and not(ns or ext).inh: err=True
        else: pass                                                 # uninstantiated or instantiated after the definition: no declaration yet
    if err: return 'R'
    if attr=='used' and any(k in('U','C','B','N','BP','PB','Ts','Ti','Ta','Tx','Mi','Mx','Gi','Bi') for k in seq): return '+'  # emitted for its use
    if attr in('used','retain') and kind=='var': return '.'      # ignored on a declaration that is no definition
    if attr in('used','retain'): return '+' if D.rec else '.'
    if attr in('section','asm'): return '+' if (D.inh and (attr=='section' or touch.inh or True)) or touch.inh else '.'
    return '+' if D.inh else '.'
if __name__=='__main__':
    P,R=pickle.load(open(sys.argv[1],'rb')); lang=sys.argv[2]; ok=bad=0; B=[]
    for n,e in P:
        p=n.split('.')
        if p[0]!=lang: continue
        _,kind,a,s=p; m=cell(a,s.split('-'),kind,e=='c'); r=eff(a,R[n,'c22'][0])
        if a=='dtor' and 'Gi' in s: r='+' if re.search(r'fini_array\S*=_Z1fv',R[n,'c22'][0]) else '.'
        if m==r: ok+=1
        else: B.append((n,m,r,R[n,'c22'][0] if r!='R' else R[n,'c22'][1][:0]))
    print('agree',ok,'differ',len(B))
    for b in B: print(*b)
