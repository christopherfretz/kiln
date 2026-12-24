import subprocess,collections,re,os,concurrent.futures as cf
AT={'section':'__attribute__((section("S")))','weak':'__attribute__((weak))','hidden':'__attribute__((visibility("hidden")))','asm':None}
def d(kw,a,typ='int',ent='f()'):   # declaration with the attribute
    return f'{kw}{typ} {ent} __asm__("L");' if a=='asm' else f'{AT[a]} {kw}{typ} {ent};'
P={}
for a in AT:
  for ent,df,use in(('f()','int f() { return 1; }','f()'),('v','int v = 1;','v')):
    k='fn' if ent=='f()' else 'var'; ns='int f();' if k=='fn' else 'extern int v;'; ext='' if k=='fn' else 'extern '
    pos={'block':f'int u() {{ {d(ext,a,ent=ent)} return {use}; }}',
         'block-unused-tmpl':f'template<class T> int u() {{ {d(ext,a,ent=ent)} return {use}; }}',
         'block-inst-tmpl':f'template<class T> int u() {{ {d(ext,a,ent=ent)} return {use}; }}\nint w = u<int>();'}
    pos['block-no-use']=f'void u() {{ {d(ext,a,ent=ent)} }}'
    pos['block-inst-tmpl-no-use']=f'template<class T> int u() {{ {d(ext,a,ent=ent)} return 0; }}\nint w = u<int>();'
    if k=='fn':
      fr=d('friend ',a) if a=='asm' else f'{AT[a]} friend int f();'
      pos['friend']=f'struct C {{ {fr} }};'; pos['friend-unused-tmpl']=f'template<class T> struct C {{ {fr} }};'; pos['friend-inst-tmpl']=f'template<class T> struct C {{ {fr} }};\nC<int> c;'
    pos['ns(control)']=d(ext,a,ent=ent)
    for pn,p in pos.items():
      for prior in('prior','no-prior'):
        n=f'{a}.{k}.{pn}.{prior}'.replace('(control)','-ctl'); P[n]=(ns+'\n' if prior=='prior' else '')+p+'\n'+df+'\n'
        open(n+'.cpp','w').write(P[n])
C={'kiln22':['kiln++','-fclang-compat=22'],'clang22':['clang++-22'],'kiln19':['kiln++','-fclang-compat=19'],'clang19':['clang++-19'],'g++13':['g++-13'],'g++14':['g++-14'],'g++16':['g++']}
def one(j):
    n,c=j; o=f'o-{n}-{c}.o'
    p=subprocess.run(C[c]+['-std=c++20','-w','-c',n+'.cpp','-o',o],capture_output=True,text=True)
    if p.returncode: return j,'rej'
    a,k=n.split('.')[:2]; s=subprocess.run(['readelf','-sW',o],capture_output=True,text=True).stdout; h=subprocess.run(['readelf','-SW',o],capture_output=True,text=True).stdout; os.remove(o)
    names={'_Z1fv','L','v'}; syms=[l.split() for l in s.splitlines() if l.split()[-1:] and l.split()[-1] in names]
    de=[x for x in syms if x[6]!='UND']
    if len(de)!=1: return j,'?%d'%len(de)
    x=de[0]; und=[y[-1] for y in syms if y[6]=='UND']; tail='+und:'+und[0] if und else ''
    if a=='asm': r=x[7]=='L'
    elif a=='weak': r=x[4]=='WEAK'
    elif a=='hidden': r=x[5]=='HIDDEN'
    else: r=bool(re.search(r'\[ *%s\] S '%x[6],h))
    return j,('yes' if r else 'no')+tail
with cf.ThreadPoolExecutor(3) as ex: R=dict(ex.map(one,[(n,c) for n in P for c in C]))
print('%-42s'%'program',*['%-9s'%c for c in C])
for n in P:
    r=[R[n,c] for c in C]; m=[] 
    for l in('22','19'):
        if R[n,'kiln'+l]!=R[n,'clang'+l]: m.append('DIFF'+l)
    print('%-42s'%n,*['%-9s'%x for x in r],*m)
