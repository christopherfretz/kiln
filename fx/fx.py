#!/usr/bin/env python3
# fx.py <kiln++>: WP-5822's 14 spellings, the template programs, extra forms, <unordered_map>; 22/19 (and C++20/23 for the header):
# exit with dump+verifier, misheaded lines, bare place=unplaced, same dump and same bytes in both modes
import resource; resource.setrlimit(resource.RLIMIT_AS,(8<<30,8<<30))
import sys,subprocess,os,re,tempfile
K=os.path.abspath(sys.argv[1]); W=int(os.environ.get('W','2'))
from concurrent.futures import ThreadPoolExecutor
E0='template <class T, bool B = true> struct E;\ntemplate <class T> struct E<T, true> { int m; static int s; int g(); typedef int N; };\n'
def C(body,par='C &x'): return E0+'template <class T> struct C : E<T> { using eh = E<T>; int f(%s) { return %s; } };\ntemplate struct C<int>;\n'%(par,body)
P=[(n,C(b,p)) for n,b,p in(
 ('eh::m + x.eh::m','eh::m + x.eh::m','C &x'),('eh::m + p->eh::m','eh::m + p->eh::m','C *p'),('eh::m + this->eh::m','eh::m + this->eh::m',''),
 ('eh::s + x.eh::g()','eh::s + x.eh::g()','C &x'),('sizeof(typename eh::N) + x.eh::m','sizeof(typename eh::N) + x.eh::m','C &x'),
 ('eh::g() + x.eh::g()','eh::g() + x.eh::g()','C &x'),('x.eh::m+eh::m','x.eh::m+eh::m','C &x'),('(*this).eh::g()','(eh::g(), (*this).eh::g())',''),
 ('E<T>::m + x.eh::m','E<T>::m + x.eh::m','C &x'),('x.E<T>::m + E<T>::m','x.E<T>::m + E<T>::m','C &x'),('eh::m + eh::m','eh::m + eh::m',''),('x.eh::m + x.eh::m','x.eh::m + x.eh::m','C &x'),
 ('C::eh::m + x.C::eh::m','C::eh::m + x.C::eh::m','C &x'),('x.eh::m alone','x.eh::m','C &x'))]
D=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))+'/'
P+=[(f,open(D+f).read()) for f in('a/p1.h','a/p2.h','a/p3s.h','a/q7.h','n/t8.h','n/t7.h','n/u5.h')]
P+=[('n/%s.h'%t,open(D+'n/%s.h'%t).read()) for t in('t1','t2','t3','t4','t5','t6','t9','t10','u6','u7')]
um='#include <unordered_map>\n%s'
P+=[('unordered_map explicit instantiation',um%'template class std::unordered_map<int, int>;\n'),('unordered_map swap',open(D+'um/u.cpp').read())]
J=[(n,s,l,c) for n,s in P for l in('22','19') for c in((20,23) if 'unordered' in n else (20,))]
def one(j):
    n,s,l,c=j; e=dict(os.environ,KILN_LLVM_DIR='/usr/lib/llvm-'+l)
    with tempfile.TemporaryDirectory() as d:
        open(d+'/t.h','w').write(s); open(d+'/e.cpp','w').write('\n')
        a=[K,'--target=x86_64-unknown-linux-gnu','-std=c++%d'%c,'-fclang-compat='+l,'-w','-ferror-limit=0','-fkiln-written-ref-keys']
        r=subprocess.run([*a,'-fsyntax-only','-fkiln-dump-written-refs','-x','c++','t.h'],cwd=d,env=e,capture_output=True,text=True,errors='replace',timeout=170)
        o=r.stdout.split('\n'); b={}; t={}
        for m,x in(('k',{}),('v',{'KILN_VERIFY_WRITTEN_REFS':'1'})):
            q=subprocess.run([*a,'-x','c++-header','t.h','-o','x.pch'],cwd=d,env={**e,**x},capture_output=True,timeout=170)
            b[m]=open(d+'/x.pch','rb').read() if os.path.exists(d+'/x.pch') else None
            t[m]=subprocess.run([*a,'-fsyntax-only','-fkiln-dump-written-refs','-include-pch','x.pch','e.cpp'],cwd=d,env=e,capture_output=True,timeout=170).stdout if b[m] else None
            if b[m]: os.unlink(d+'/x.pch')
        pl=sorted({re.sub(r'.*place=(\S+).*',r'\1',x) for x in o if 'key=partial' in x and ' place=' in x and 'unplaced' not in x}) if 'unordered' not in n else [re.sub(r'.*place=(\S+).*',r'\1',x) for x in o if 'key=partial:std::__detail::_Hashtable_ebo_helper' in x and re.search(r'place=spec-entry:nns@hashtable_policy.h:(1401|1787)',x)]
        bad=r.returncode or 'misheaded' in r.stderr or any(x.endswith(' place=unplaced') or 'reason=misheaded' in x for x in o) or t['k'] is None or t['k']!=t['v']
        return bool(bad),f"{'BAD ' if bad else 'ok  '} L{l} C++{c} exit={r.returncode} misheaded={r.stderr.count('misheaded link')} dump {'same' if t['k'] is not None and t['k']==t['v'] else 'DIFFERS'} bytes {'same' if b['k']==b['v'] else 'differ'} | {n} | {' '.join(pl)[:230]}"
n=0
with ThreadPoolExecutor(W) as ex:
    for bad,l in ex.map(one,J): n+=bad; print(l,flush=True)
print('runs',len(J),'bad',n)
