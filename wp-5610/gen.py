import os
OPS={'ne':'!=','lt':'<','le':'<=','gt':'>','ge':'>='}
T='$B/wp-5610-probes/t/'
for f in os.listdir(T): os.remove(T+f)
rows=[]
HEAD='''#include <compare>
int who; const void* first;
#define W(n, a) who = n, first = &a
#define R(op) int main() { %s a{1}, b{2}; bool r = a op b; return who * 4 + (first == &b ? 2 : 0) + r; }
'''
def w(name,cls,body,main):
    s='#include <compare>\nint who; const void* first;   // exit code: who * 4 + (operands swapped ? 2 : 0) + result\n'+body+main
    open(T+name+'.cpp','w').write(s); rows.append((cls,name))
def prim(op):
    """return type, body for primary; member and nonmember"""
    return ('bool','x.v == y.v','==') if op=='ne' else ('std::strong_ordering','x.v <=> y.v','<=>')
def nm(n,ty,op,pre='',decl=False,t2=None):
    rt,b,p=prim(op); t2=t2 or f'const {ty}&'
    h=f'{pre}{rt} operator{p}(const {ty}& x, {t2} y)'
    return h+';' if decl else h+f' {{ who = {n}; first = &x; return {b}; }}'
def mem(n,ty,op):
    rt,b,p=prim(op)
    return f'{rt} operator{p}(const {ty}& y) const {{ who = {n}; first = this; const {ty}& x = *this; return {b}; }}'
def mainf(ty,op): return f'int main() {{ {ty} a{{1}}, b{{2}}; bool r = a {OPS[op]} b; return who * 4 + (first == &b ? 2 : 0) + r; }}\n'
FORMS=['in','out','friend','nonmem']
def sec(form,ty,op):
    """(in-class text, after-class text)"""
    o=OPS[op]
    return {'in':(f'bool operator{o}(const {ty}&) const = default;',''),
     'out':(f'bool operator{o}(const {ty}&) const;',f'bool {ty}::operator{o}(const {ty}&) const = default;\n'),
     'friend':(f'friend bool operator{o}(const {ty}&, const {ty}&) = default;',''),
     'nonmem':(f'friend bool operator{o}(const {ty}&, const {ty}&);',f'bool operator{o}(const {ty}&, const {ty}&) = default;\n')}[form]
def build(op,form,p):
    i,o=sec(form,'L',op)
    if p=='member': return f'namespace n {{\nstruct L {{ int v; {mem(1,"L",op)}\n  {i} }};\n{o}}}\n'
    if p=='ns': return f'namespace n {{\nstruct L; {nm(2,"L",op,decl=True)}\nstruct L {{ int v; {i} }};\n{o}{nm(2,"L",op)}\n}}\n'
    if p=='ord': return f'namespace n {{ struct L; }}\n{nm(3,"n::L",op,decl=True)}\nnamespace n {{\nstruct L {{ int v; {i} }};\n{o}}}\n{nm(3,"n::L",op)}\n'
    if p=='hidden': return f'namespace n {{\nstruct L {{ int v; {nm(4,"L",op,pre="friend ")}\n  {i} }};\n{o}}}\n'
    rt,b,pp=prim(op)
    if p=='tmpl': return f'namespace n {{\ntemplate <class T> {rt} operator{pp}(const T& x, const T& y) {{ who = 5; first = &x; return {b}; }}\nstruct L {{ int v; {i} }};\n{o}}}\n'
    if p=='tmplord': return f'template <class T> {rt} operator{pp}(const T& x, const T& y) {{ who = 5; first = &x; return {b}; }}\nnamespace n {{\nstruct L {{ int v; {i} }};\n{o}}}\n'
    if p=='rev': return f'namespace n {{\nstruct L; {nm(6,"L",op,decl=True,t2="L")}\nstruct L {{ int v; {i} }};\n{o}{nm(6,"L",op,t2="L")}\n}}\n'
    if p=='using': return f'namespace n {{ struct L; }}\nnamespace m {{ {nm(7,"n::L",op,decl=True)} }}\nusing m::operator{pp};\nnamespace n {{\nstruct L {{ int v; {i} }};\n{o}}}\nnamespace m {{ {nm(7,"n::L",op)} }}\n'
    if p=='udir': return f'namespace n {{ struct L; }}\nnamespace m {{ {nm(8,"n::L",op,decl=True)} }}\nusing namespace m;\nnamespace n {{\nstruct L {{ int v; {i} }};\n{o}}}\nnamespace m {{ {nm(8,"n::L",op)} }}\n'
PR=['member','ns','ord','hidden','tmpl','tmplord','rev','using','udir']
for op in OPS:
    for form in FORMS:
        for p in PR: w(f'{op}_{form}_{p}','M',build(op,form,p),mainf('n::L',op))
# class templates and local classes
def ctx(op):
    o=OPS[op]; rt,b,pp=prim(op); body=f'{{ who = %d; first = &x; return {b}; }}'
    i='bool operator%s(const L&) const = default;'%o
    fr='friend bool operator%s(const L&, const L&) = default;'%o
    M='int main() { n::L<int> a{1}, b{2}; bool r = a %s b; return who * 4 + (first == &b ? 2 : 0) + r; }\n'%o
    ot=(f'bool operator{o}(const L&) const;', f'template <class T> bool L<T>::operator{o}(const L&) const = default;\n')
    fwd='namespace n { template <class T> struct L; }\n'
    for fm,(ic,af) in {'in':(i,''),'out':ot,'friend':(fr,'')}.items():
        w(f'ct_{op}_{fm}_member','T',f'namespace n {{\ntemplate <class T> struct L {{ T v; {mem(1,"L",op)}\n  {ic} }};\n{af}}}\n',M)
        w(f'ct_{op}_{fm}_hidden','T',f'namespace n {{\ntemplate <class T> struct L {{ T v; {nm(4,"L",op,pre="friend ")}\n  {ic} }};\n{af}}}\n',M)
        w(f'ct_{op}_{fm}_nstmpl','T',fwd+f'namespace n {{\ntemplate <class T> {rt} operator{pp}(const L<T>& x, const L<T>& y);\ntemplate <class T> struct L {{ T v; {ic} }};\n{af}template <class T> {rt} operator{pp}(const L<T>& x, const L<T>& y) {body%2}\n}}\n',M)
        w(f'ct_{op}_{fm}_ordtmpl','T',fwd+f'template <class T> {rt} operator{pp}(const n::L<T>& x, const n::L<T>& y);\nnamespace n {{\ntemplate <class T> struct L {{ T v; {ic} }};\n{af}}}\ntemplate <class T> {rt} operator{pp}(const n::L<T>& x, const n::L<T>& y) {body%3}\n',M)
        w(f'ct_{op}_{fm}_nsnontmpl','T',fwd+f'namespace n {{\n{nm(2,"L<int>",op,decl=True)}\ntemplate <class T> struct L {{ T v; {ic} }};\n{af}{nm(2,"L<int>",op)}\n}}\n',M)
        w(f'ct_{op}_{fm}_ordnontmpl','T',fwd+f'{nm(3,"n::L<int>",op,decl=True)}\nnamespace n {{\ntemplate <class T> struct L {{ T v; {ic} }};\n{af}}}\n{nm(3,"n::L<int>",op)}\n',M)
    loc=lambda d,t: f'{d}int f() {{ struct L {{ int v; {t} }}; L a{{1}}, b{{2}}; bool r = a {o} b; return who * 4 + (first == &b ? 2 : 0) + r; }}\n'
    tm=f'template <class T> {rt} operator{pp}(const T& x, const T& y) {body%5}\n'
    w(f'lc_{op}_member','T',loc('',mem(1,'L',op)+'\n  '+i),'int main() { return f(); }\n')
    w(f'lc_{op}_tmpl','T',loc(tm,i),'int main() { return f(); }\n')
    w(f'lc_{op}_tmplord','T',tm+'namespace n { '+loc('',i)+'}\n','int main() { return n::f(); }\n')
    # a base's operator, found only by ordinary lookup, on a local class
    base=f'struct B {{ int v; }};\n{nm(9,"B",op)}\n'
    w(f'lc_{op}_base','T',base+f'int f() {{ struct L : B {{ {i} }}; L a{{{{1}}}}, b{{{{2}}}}; bool r = a {o} b; return who * 4 + r; }}\n','int main() { return f(); }\n')
    w(f'lct_{op}_tmpl','T',tm+f'template <class T> int f() {{ struct L {{ T v; {i} }}; L a{{1}}, b{{2}}; bool r = a {o} b; return who * 4 + (first == &b ? 2 : 0) + r; }}\n','int main() { return f<int>(); }\n')
for op in OPS: ctx(op)
open('$B/wp-5610-probes/rows.txt','w').write('\n'.join(f'{c} {n}' for c,n in rows)+'\n')
print(len(rows))
