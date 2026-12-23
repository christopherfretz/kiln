# every instantiation entry x mention x trigger; the observable is whether B<int>'s static_assert fires (or an accept/reject)
PRE='''template<class T> struct B { static_assert(sizeof(T)==0); static constexpr int v=5; };
template<class T> constexpr int bv = B<T>::v;
template<class T> constexpr int cv = sizeof(T);
template<class T> constexpr int bad(){ static_assert(sizeof(T)==0); return 5; }
template<class T> constexpr int five(){ return 5; }
template<class T> int nc(){ static_assert(sizeof(T)==0); return 5; }
template<class T> struct L { int x; constexpr L(int a): x(a) { static_assert(sizeof(T)==0); } };
template<class T> struct X { static const int m; }; template<class T> const int X<T>::m = B<T>::v;
template<class T> constexpr int ar[]={1,2,3};
template<class T> struct Z { static const int a[]; static constexpr int c[]={1,2}; }; template<class T> const int Z<T>::a[]={1,2,3,4};
template<class T> const auto av = five<T>();
template<class T> const auto bav = B<T>::v;
template<class T> struct Y { static const int m; }; template<class T> const int Y<T>::m = 7;
struct Q { int i; constexpr operator int() const { return i; } };
template<class T> struct CV { template<class U> constexpr operator U() const { return U(3); } };
template<class T, int N> struct I { static constexpr int n=N; };
'''
M={ # mention -> int-valued expression
 'var':'bv<T>', 'szvar':'(int)sizeof(bv<T>)', 'dtvar':'(int)sizeof(decltype(bv<T>))','bracevar':'(int)sizeof(int{bv<T>})',
 'szbf':'(int)sizeof(bad<T>())','bracefn':'(int)sizeof(int{bad<T>()})','narrow':'(int)sizeof(char{five<T>()})','narrowvar':'(int)sizeof(char{cv<T>})',
 'szarr':'(int)(sizeof(ar<T>)+sizeof(Z<T>::a)+sizeof(Z<T>::c))','szauto':'(int)sizeof(av<T>)','szbauto':'(int)sizeof(bav<T>)','narrowconv':'(int)sizeof(char{CV<T>{}})',
 'cond':'(int)sizeof(int[bv<T>])','narrowmem':'(int)sizeof(char{X<T>::m})','big':'(int)sizeof(char{cv<T>+600})',
 'szmem':'(int)sizeof(X<T>::m)','noexvar':'(int)noexcept(bv<T>)','fn':'bad<T>()','bracenc':'(int)sizeof(int{nc<T>()})','szctor':'(int)sizeof(int{L<T>(1).x})','targ':'(int)sizeof(I<T,bv<T>>)',
 'val':'(cv<T> ==sizeof(T)?3:-5)','valtarg':'(I<T,cv<T>>::n==sizeof(T)?3:-5)','valmem':'(Y<T>::m==7?3:-5)','valszt':'(sizeof(int[cv<T>])==16?3:-5)','valdt':'(sizeof(decltype(I<T,cv<T>>::n))==4?3:-5)',
 'reqvar':'(int)requires{ bv<T>; }','reqbrace':'(int)requires{ int{bv<T>}; }','lamvar':'(int)sizeof([]{ return bv<T>; }())',
}
E={ # entry -> (declarations, expression that triggers it)
 'body':('template<class T> auto f(){ return $; }','f<int>()'),
 'cxbody':('template<class T> constexpr auto f(){ return $; }','f<int>()'),
 'classbody':('template<class T> struct S { int a[$+1]; };','S<int>{}.a[0]'),
 'classsa':('template<class T> struct S { static_assert($>=0); int a; };','S<int>{}.a'),
 'varinit':('template<class T> const auto v = $;','v<int>'),
 'varinitcx':('template<class T> constexpr int v = $;','v<int>'),
 'defarg':('template<class T> int f(int=$);','f<int>()'),
 'nsdmi':('template<class T> struct S { int a=$; };','S<int>{}.a'),
 'lambda':('template<class T> auto f(){ return []{ return $; }(); }','f<int>()'),
 'noexspec':('template<class T> int f() noexcept($>0);','(int)noexcept(f<int>())'),
 'reqclause':('template<class T> requires ($>=0) int f(T);','f(1)'),
 'concept':('template<class T> concept C=($>=0); template<C T> int f(T);','f(1)'),
 'conceptreq':('template<class T> concept C=requires{ $; }; template<C T> int f(T);','f(1)'),
 'conceptnreq':('template<class T> concept C=requires{ requires ($>=0); }; template<C T> int f(T);','f(1)'),
 'alias':('template<class T> using A=int[$+1]; template<class T> int f(A<T>*);','f<int>(nullptr)'),
 'deftargN':('template<class T,int=$> int f(T);','f(1)'),
 'deftargT':('template<class T,class=int[$+1]> int f(T);','f(1)'),
 'deftargDT':('template<class T,class=decltype($)> int f(T);','f(1)'),
 'sigdt':('template<class T> auto f(T)->decltype($);','f(1)'),
 'sigab':('template<class T> int f(int(*)[$+1]);','f<int>(nullptr)'),
 'explicit':('template<class T> struct S { explicit($>0) S(int); int a; };','S<int>(1).a'),
 'enum':('template<class T> struct S { enum E { e=$ }; };','(int)S<int>::e'),
 'partial':('template<class T,class=void> struct S { int a; }; template<class T> struct S<T,decltype((void)($))> { int a; };','S<int>{}.a'),
 'defctor':('template<class T> struct D { int q=$; }; template<class T> struct S { D<T> d; int a; };','S<int>{}.a'),
 'memfn':('template<class T> struct S { int g(){ return $; } };','S<int>{}.g()'),
 'cxmemfn':('template<class T> struct S { constexpr int g(){ return $; } };','S<int>{}.g()'),
 'bitfield':('template<class T> struct S { int a:$+1; };','(int)sizeof(S<int>)'),
}
TR={ # trigger
 'ev':'int r=@;','dt':'using R=decltype(@);','sz':'int r=sizeof(@);','sasz':'static_assert(sizeof(@)>0);',
 'intmpl':'template<class U> int h(U){ return sizeof(@); } int r=h(1);', 'brdt':'using R=decltype(int{@});',
 'targsz':'I<int,sizeof(@)> r;',
}
def gen():
    for e,(d,x) in E.items():
        for m,s in M.items():
            for t,tr in TR.items():
                yield f'{e}.{m}.{t}', PRE+d.replace('$','('+s+')' if 0 else s)+'\n'+tr.replace('@',x)+'\n'
