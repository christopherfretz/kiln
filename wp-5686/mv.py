import subprocess,re
H='struct S { int x; }; struct Q { int x; }; template<class P> concept C = requires(P p) { p->x; }; template<class P> concept D = requires(P p) { p.x; };\n'
L={'auto-req':'[](auto *p) requires C<decltype(p)> { return 1; }((T *)nullptr)','C-auto':'[](D auto p) { return 1; }(T{})','tmpl':'[]<class U>(U *p) requires C<U *> { return 1; }((T *)nullptr)','tmplC':'[]<D U>(U p) { return 1; }(T{})','tmplreq':'[]<class U> requires D<U> (U p) { return 1; }(T{})','C-auto-ref':'[](const D auto &p) { return p.x; }(T{})'}
P={'alias':('template<class T> using al = decltype(%s);','al<{0}> v{1};'),
'deftype':('template<class T, class V = decltype(%s)> struct G {{}};','G<{0}> v{1};'),
'defnontype':('template<class T, int V = %s> struct G {{}};','G<{0}> v{1};'),
'fnreq':('template<class T> requires (%s == 1) constexpr int f(T) {{ return 1; }}','int v{1} = f({0}{{}});'),
'fntrail':('template<class T> constexpr int f(T) requires (%s == 1) {{ return 1; }}','int v{1} = f({0}{{}});'),
'clsreq':('template<class T> requires (%s == 1) struct G {{}};','G<{0}> v{1};'),
'aliasreq':('template<class T> requires (%s == 1) using al = int;','al<{0}> v{1};'),
'partial':('template<class T> struct G {{ int a; }}; template<class T> requires (%s == 1) struct G<T> {{ int b; }};','G<{0}> v{1};'),
'concept':('template<class T> concept K = %s == 1; template<K T> constexpr int f(T) {{ return 1; }}','int v{1} = f({0}{{}});'),
'vartype':('template<class T> decltype(%s) w = 1;','int v{1} = w<{0}>;'),
'explicit':('struct G {{ template<class T> explicit(%s == 1) G(T) {{}} }};','G v{1}({0}{{}});'),
'body':('template<class T> int f(T) {{ return %s; }}','int v{1} = f({0}{{}});')}
def keys(k,src):
    open('t.cpp','w').write(src); p=subprocess.run([k,'-std=c++20','-w','-fsyntax-only','-fkiln-written-ref-keys','-fkiln-dump-written-refs','t.cpp'],capture_output=True,text=True,stdin=subprocess.DEVNULL)
    return p.returncode,{m[1]:m[2] for m in re.finditer(r'^keys  key=(sat:\S*(?: \S+)*?) (rows=.*)$',p.stdout+p.stderr,re.M) if 'lambda' in m[1] and re.search(r'S( \*)?>',m[1])}
import sys
for lab,k in [('main','$B/bin/main-301d44dbb/kiln++'),('new','$B/wp-5686-probes/k/kiln++'),]:
    print('=====',lab)
    for pn,(d,u) in P.items():
        for ln,l in L.items():
            dd=d.replace('{{','{').replace('}}','}') % l
            one=H+dd+'\n'+u.format('S',0)+'\n'; two=H+dd+'\n'+u.format('Q',1)+' '+u.format('Q',2)+'\n'+u.format('S',0)+'\n'
            r1,a=keys(k,one); r2,b=keys(k,two)
            na={re.sub(r'@\S+','',x) for x in a}; nb={re.sub(r'@\S+','',x) for x in b}
            num=[x for x in a if 'unaccounted=?' not in a[x]]
            if r1 or r2: print(pn,ln,'rc',r1,r2)
            elif na!=nb and num: print('MOVES+NUMBER',pn,ln,[a[x] for x in num][:2])
