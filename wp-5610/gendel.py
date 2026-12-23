import re,subprocess,collections
P='$B/wp-5610-probes/t/'; W='$B/worktrees/wp-5610/tests/conformance/class.compare.secondary/'
rows=[l.split()[1] for l in open('$B/wp-5610-probes/rowsc.txt')]
OPS={'ne':'!=','lt':'<','ge':'>='}
FRUSE={'d01_none_friend','d03_ambig_member_friend','d06_deleted_hidden','d06_deleted_member','d23_ct_deleted'}
SKIP3={'d07_struct_nonmember','d07_void_nonmember'}
def name(n):
    m=re.match(r'(d\d+)_(ne|lt|ge)_(.*)',n); return (m[1]+'_'+m[3],m[2],m[3]) if m else (n,None,n[4:])
def prog(n):
    k,op,short=name(n); s=open(P+n+'.cpp').read()
    s=s.replace('#include <compare>\n','').replace('\nint main() {}','').replace('int main() {','int f() {').rstrip()
    s=re.sub(r'\nint main\(\) { return 0; }','',s)
    if op and k in FRUSE: s=re.sub(r'\nbool use\(.*','',s)+'\nstatic_assert(!usable<L>);'
    if op and short.startswith('unused_friend') or not op: pass
    if short in ('noexcept','constexpr'): short+='_'
    return short,s
def cut(t):
    # clang qualifies the class name in these two, kiln does not (on main as well); validity-text.cpp has the whole text
    t=re.sub(r"(member of) '\w+::B'.*",r'\1',t)
    return re.sub(r" \(with operand types 'const \w+::L'.*",'',t)
def annotate(path,std,args=()):
    """append the expected comments clang 22 gives; clang 19 must agree"""
    res=[]
    for v in('22','19'):
        r=subprocess.run([f'clang++-{v}',f'-std={std}','-fsyntax-only','-ferror-limit=0','-Wno-tautological-constant-compare',*args,path],capture_output=True,text=True,cwd=W)
        d=[]
        for l in r.stderr.splitlines():
            m=re.match(r'(.*?):(\d+):\d+: (error|warning|note): (.*?)( \[-W[^\]]*\])?$',l)
            if m: d.append((m[1],int(m[2]),m[3],cut(m[4].strip())))
        res.append(d)
    assert res[0]==res[1],[x for x in res[0]+res[1] if x not in res[0] or x not in res[1]][:5]
    by=collections.defaultdict(collections.OrderedDict)
    for f,l,s,t in res[0]:
        assert f.endswith(path) ,f
        by[l][(s,t)]=by[l].get((s,t),0)+1
    src=open(W+path).read().split('\n'); out=[]
    for i,l in enumerate(src,1):
        out.append(l)
        for j,((s,t),c) in enumerate(by.get(i,{}).items()):
            out.append(('// expected-%s@-%d %s{{%s}}'%(s,len([1 for _ in range(j)])+1,f'{c} ' if c>1 else '',t)))
    return '\n'.join(out),sum(len(v) for v in by.values())
HEAD='''// [class.compare.secondary]/2: when a defaulted `%s` stays deleted or
// ill-formed, and the valid forms next to it (WP-5610): no usable %s, one
// that is ambiguous, inaccessible, deleted or declared too late, an operator
// of the same name that is the better match, a result that is not usable.
//@ verify
//@ std: %s
//@ args: -Wno-tautological-constant-compare -ferror-limit=0
#include "../cmp.categories/Inputs/compare.h"
template <class T> concept usable = requires(const T& a, const T& b) { a %s b; };
'''
def main():
    for op,o in OPS.items():
        for std,sfx in(('c++20',''),('c++23','-cxx23')):
            s=HEAD%(o,'`==`' if op=='ne' else '`<=>`',std,o); cnt=0
            for n in rows:
                k,p,short=name(n)
                if p not in(op,) and not(p is None and op=='ne'): continue
                if op!='ne' and k in SKIP3: continue
                if k=='d11_constexpr_from_nonconstexpr': pass
                sh,b=prog(n); cnt+=1
                s+=f'namespace {sh} {{\n{b}\n}}\n'
            f=f'validity-{op}{sfx}.cpp'; open(W+f,'w').write(s)
            t,nd=annotate(f,std); open(W+f,'w').write(t)
            print(f,cnt,'programs',nd,'expected')

main()
T="""// [class.compare.secondary]/2: the whole text of the diagnostics that name
// the class, at global scope (WP-5610): a private member of a base, and a
// comparison ambiguous with its own reversed form, which is accepted with the
// warning its written form draws. The other cases are in validity-*.cpp.
//@ verify
//@ std: c++20
#include "../cmp.categories/Inputs/compare.h"
"""
for o,p,r in(('!=','==','bool'),('<','<=>','std::strong_ordering')):
    n='N' if o=='!=' else 'T'
    T+=f"""struct {n}B {{ int v; private: {r} operator{p}(const {n}B&) const; }};
struct {n}L : {n}B {{ bool operator{o}(const {n}L&) const = default; }};
struct {n}F : {n}B {{ friend bool operator{o}(const {n}F&, const {n}F&) = default; }};
struct {n}G; struct {n}A {{ {n}A(const {n}G&); }}; {r} operator{p}(const {n}G&, {n}A);
struct {n}G {{ bool operator{o}(const {n}G&) const = default; }};
bool use(const {n}G& a, const {n}G& b) {{ return a {o} b; }}
"""
open(W+'validity-text.cpp','w').write(T)
t,n=annotate('validity-text.cpp','c++20'); open(W+'validity-text.cpp','w').write(t); print('validity-text',n)
