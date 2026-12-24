import subprocess,sys
K=sys.argv[1]  # the kiln++ to ask
want={'e01':'C{C{}}','e02':'C{(C{})}','e03':'C{(C{})}','e04':'C((C{}))','e05':'C{C{}}','e06':'G{G{}}','e07':'B<Id<21>>()','e08':'B<Id<21>>{}','e10':'new B<Id<21>>()','e11':'new B<Id<21>>{}','e12':'new B<Id<21>>(1)','e13':'new B<Id<21>>{1}','e15':'new C{C{}}','e16':'new C{(C{})}','e17':'new C(C{})','e18':'new B<Id<21>>[3]','e19':'new B<Id<21>>[3]{}','e25':'C{(C{})}','e26':'C{(C{})}','e33':'C{(C{})}','e34':'C{(C{})}'}
forms=dict(l.rstrip('\n').split(' ',1) for l in open('forms.txt'))
for n,w in want.items():
    src=open(n+'.cpp').read(); a=src.index(w,src.index('void t(')); b=a+len(w); r=[]
    for lv in('22','19'):
        o=subprocess.run([K,'-std=c++20','-fclang-compat='+lv,'-fsyntax-only','-fkiln-dump-expr-extents',n+'.cpp'],capture_output=True,text=True).stdout
        N=[(q[0],int(q[2]),int(q[3])) for q in (l.split('\t') for l in o.splitlines()) if len(q)==4 and q[2].isdigit() and q[3].isdigit()]
        ex=[k for k,x,y in N if (x,y)==(a,b)]; inn=sorted({(x,y) for k,x,y in N if a<=x and y<=b and (x,y)!=(a,b) and k!='ParenExpr'},key=lambda t:t[0]-t[1])
        r.append('exact '+ex[-1] if ex else 'NO node with this range; largest inside: '+repr(src[inn[0][0]:inn[0][1]]) if inn else 'none')
    print(f'{n} {forms[n]:32} {w:18} 22: {r[0]} | 19: {"same" if r[0]==r[1] else r[1]}')
