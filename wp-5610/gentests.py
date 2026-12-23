import re,subprocess,sys,collections
P='$B/wp-5610-probes/t/'; W='$B/worktrees/wp-5610/tests/conformance/class.compare.secondary/'
rows=[l.split()[1] for l in open('$B/wp-5610-probes/rows.txt')]
def body(n):
    s=open(P+n+'.cpp').read().split('\n')[2:]
    s='\n'.join(s).rstrip()
    s=s.replace('x.v == y.v','x.v PRIMARY y.v').replace('operator==','operator PRIMARY').replace('operator!=','operator SECONDARY')
    s=re.sub(r'bool (operator PRIMARY)',r'RESULT \1',s).replace('a != b','a SECONDARY b')
    s=re.sub(r'first == &b \? 2 : 0',r'first == &b ? 2 : 0',s)
    return s.replace('int main()','int run()')
WHO={'member':1,'ns':2,'nstmpl':2,'nsnontmpl':2,'ord':3,'ordtmpl':3,'ordnontmpl':3,'hidden':4,'tmpl':5,'tmplord':5,'rev':6,'using':7,'udir':8,'base':9}
ORD={'ord','tmplord','using','udir','ordtmpl','ordnontmpl'}
sh=[]
for n in rows:
    p=n.split('_')
    if p[0]=='ne': k='_'.join(p[1:]); cl=p[1] in('out','nonmem') and p[2] in ORD
    elif p[0] in('ct','lc','lct') and p[1]=='ne': k=p[0]+'_'+'_'.join(p[2:]); cl=p[0]=='ct' and p[2]=='out' and p[3] in ORD
    else: continue
    sh.append((k,n,WHO[p[-1]],cl))
KEY='''// PRIMARY, SECONDARY and RESULT name the operators; GROUP the namespace.
// `run` returns who * 4 + (operands swapped ? 2 : 0) + the result, where
// who is the operator called: 1 a member, 2 a non-member of the class's
// namespace, 3 one only ordinary lookup finds, 4 a hidden friend, 5 a
// template, 6 one whose second parameter is by value, 7 one a
// using-declaration and 8 one a using-directive makes visible, 9 one of a
// base class. The last four of `in`, `out`, `friend`, `nonmem` say where the
// comparison is defaulted: in the class, outside it, as a friend in the
// class, as a friend outside it. `ct_`: a class template; `lc_`: a local
// class; `lct_`: a local class of a template.
'''.replace('The last four of `in`','`in`').replace('`nonmem` say','`nonmem` say')
def inc(name,want):
    s='namespace GROUP {\nint who;\nconst void* first;\n'
    c=''
    for k,n,w,cl in sh:
        if cl!=want: continue
        s+=f'namespace {k} {{\n{body(n)}\n}}\n'; c+=f'  CHECK({k}, {w});\n'
    s+='void check() {\n'+c+'}\n}\n'
    open(W+'Inputs/'+name,'w').write('// The programs of a defaulted secondary comparison (WP-5610), one per namespace.\n'+KEY+s)
import os; os.makedirs(W+'Inputs',exist_ok=True)
inc('selected-operator.inc',False); inc('selected-operator-ordinary.inc',True)
D='''#include "../cmp.categories/Inputs/compare.h"
extern "C" int printf(const char*, ...);
int bad;
void check_one(const char* op, const char* what, int got, int want) {
  if (got != want) { printf("%s %s: got %d, want %d\\n", op, what, got, want); bad = 1; }
}
#define TEXT2(x) #x
#define TEXT(x) TEXT2(x)
#define CHECK(ns, w) check_one(TEXT(SECONDARY), #ns, ns::run(), w * 4 + (1 SECONDARY 2))
'''
def test(name,incname,std,head,extra):
    s=head+'//@ expect: run\n'+f'//@ std: {std}\n'+extra+D
    s+='#define PRIMARY ==\n#define RESULT bool\n#define GROUP ne\n#define SECONDARY !=\n#include "Inputs/%s"\n#undef GROUP\n#undef SECONDARY\n#undef PRIMARY\n#undef RESULT\n#define PRIMARY <=>\n#define RESULT std::strong_ordering\n'%incname
    for g,o in(('lt','<'),('le','<='),('gt','>'),('ge','>=')):
        s+=f'#define GROUP {g}\n#define SECONDARY {o}\n#include "Inputs/{incname}"\n#undef GROUP\n#undef SECONDARY\n'
    s+='int main() {\n  ne::check();\n  lt::check();\n  le::check();\n  gt::check();\n  ge::check();\n  return bad;\n}\n'
    open(W+name,'w').write(s)
H='''// [class.compare.secondary]/2: a defaulted `!=`, `<`, `<=`, `>` or `>=`
// calls the `==` or `<=>` overload resolution selects, however lookup finds
// it: a member, a hidden friend, a template or a non-member declared before
// the class (WP-5610). Each program tells which operator was called.
'''
H2='''// [class.compare.default]/1, [class.compare.secondary]/2: a comparison
// defaulted outside its class uses an `==` or `<=>` that only ordinary
// lookup at the `= default` finds (WP-5610). GCC agrees; clang 19 and 22 do
// argument-dependent lookup only and reject the definition.
'''
SK='//@ skip(clang): clang 19 and 22 do only argument-dependent lookup for a comparison defaulted outside its class\n//@ oracle: gcc\n'
for std,sfx in(('c++20',''),('c++23','-cxx23')):
    test(f'selected-operator-run{sfx}.cpp','selected-operator.inc',std,H,'')
    test(f'selected-operator-ordinary-run{sfx}.cpp','selected-operator-ordinary.inc',std,H2,SK)
print(sum(1 for x in sh if not x[3]),sum(1 for x in sh if x[3]))
