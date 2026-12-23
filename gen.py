import random,sys
def prog(seed):
    r=random.Random(seed); o=['extern "C" int printf(const char*,...);','inline int cnt=0; int f(int);','struct D{int n; D(int k):n(f(k)){} ~D(); };','template<class T,int I> struct S{ static int m; inline static int im=f(1000+I); static D d; };','template<class T,int I> int S<T,I>::m=f(2000+I);','template<class T,int I> D S<T,I>::d(3000+I);','template<class T> int vt=f(4000+sizeof(T));','template<class T> int fn(){ return vt<T>; }']
    ty=['char','short','int','long','double','char*','short*']; n=0
    for i in range(r.randint(8,22)):
        k=r.randrange(17); n+=1; t=r.choice(ty); c=r.randrange(6)
        o.append([f'int a{n}=f({n});',f'inline int b{n}=f({n});',f'static int s{n}=f({n}); int us{n}(){{return s{n};}}',f'int u{n}=S<{t},{c}>::m;',f'template struct S<{t},{c+10*n}>;',f'extern template struct S<{t},{c+10*n}>; int e{n}=S<{t},{c+10*n}>::m;',f'__attribute__((init_priority({r.choice([200,300,65535,101])}))) D p{n}({n});',f'thread_local int t{n}=f({n}); int ut{n}(){{return t{n};}}',f'int w{n}=vt<{t}>;',f'namespace N{n}{{ inline D x{n}({n}); static int y{n}=f({n}); int z{n}(){{return y{n};}} }}',f'template<> int S<{t},{c+100*n}>::m=f({n}); ',f'struct K{n}{{ inline static int q=f({n}); static D r; }}; D K{n}::r({n});',f'int g{n}(){{ static int l=f({n}); return S<{t},{c}>::d.n+l; }}',f'constinit D* cp{n}=nullptr; D cd{n}[2]={{D({n}),D({n}+1)}};',f'template int vt<{t}{"*"*(n%5+2)}>;',f'int (*fp{n})()=&fn<{t}>; int h{n}=fp{n}();',f'__declspec_dummy{n}' if False else f'inline thread_local int it{n}=f({n}); int uit{n}(){{return it{n};}}'][k])
    return '\n'.join(o)+'\n'
for s in range(int(sys.argv[1]),int(sys.argv[2])): open(f'g/{s}.cpp','w').write(prog(s))
