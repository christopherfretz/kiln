#!/usr/bin/env python3
"""WP-5912 grid generator. One cell = (row, column, loser form). cells() yields dicts:
id,row,col,loser,na | (friend,hard,cfriend,chard: program texts, want: expected `who`).
Exit value of a friend program: who*60 + (instantiated ? 50 : 7).
who: 1 = the winner ran, 2 = the template ran, 3 = the less constrained non-template, 0 = neither (built-in, SFINAE false)."""
FORMS = ['decltype', 'param', 'targ', 'requires', 'noexcept']

def prelude(kind):
    body = 'friend int hook(int) { return 1; }' if kind == 'friend' else 'static_assert(sizeof(T) == 0, "HARD");'
    return ('int hook(int) __attribute__((weak));\n'
            'namespace N { struct K {}; template <class U> struct B {}; struct D : B<int> {}; }\n'
            'using N::K; using N::B; using N::D;\n'
            f'template <class T> struct Set {{ {body} using type = K; }};\n'
            'template <class X, class Y> struct Id {{ using t = Y; }};\n'.replace('{{', '{').replace('}}', '}') +
            'template <class T> concept C1 = sizeof(T) > 0;\n'
            'int who;\n'
            'B<int> b; const B<int> cb{}; D d; const D cd{}; short sh; int in; const int cin_ = 1; int arr[3]; int fn(int) { return 0; }\n'
            'int nfn(int) noexcept { return 0; } enum E1 { e1 }; enum class E2 { x }; E1 ev; E2 fv; struct BF { int bits : 5; } bf;\n')

END = 'return who * 60 + (&hook != nullptr ? 50 : 7); }\n'

def loser(name, params, form, ret='int', rexpr='int()', body='{ who = 2; return %s; }', tp='class T', quals='',
          extra=None, ctor=False, defarg=False, pre='', con=None, tn='T'):
    """The losing template. Returns None when `form` cannot be written there."""
    p = list(params)
    if form == 'param':
        if extra is False: return None
        p.append(f'typename Set<{tn}>::type' + (' = {}' if defarg else ''))
    tl = tp
    if form == 'targ': tl += f', class = typename Set<{tn}>::type'
    req = []
    if con: req.append(con)
    if form == 'requires': req.append(f'(sizeof(Set<{tn}>) > 0)')
    rq = ('requires ' + ' && '.join(req) + ' ') if req else ''
    ne = f' noexcept(sizeof(Set<{tn}>) > 0)' if form == 'noexcept' else ''
    b = body % rexpr if '%s' in body else body
    if ctor:
        if form == 'decltype': return None
        return f'template <{tl}> {rq}{pre}{name}({", ".join(p)}){quals}{ne} {b}'
    if form == 'decltype':
        return f'template <{tl}> {rq}{pre}auto {name}({", ".join(p)}){quals} -> decltype(sizeof(Set<{tn}>), {rexpr}) {b}'
    return f'template <{tl}> {rq}{pre}{ret} {name}({", ".join(p)}){quals}{ne} {b}'

class Col:
    def __init__(s, name, pw, pl, args, mode='', two=None, plainonly=False):
        s.name, s.pw, s.pl, s.args, s.mode, s.two, s.plainonly = name, pw, pl, args, mode, two, plainonly

def one(name, w, l, ty, ex, **k): return Col(name, [w], [l], [(ty, ex)], **k)
def pair(name, w, ty, ex, **k):  # first parameter the same in both, T from the second
    return Col(name, [w, 'B<int>'], [w, 'B<T>'], [(ty, ex), ('B<int>&', 'b')], **k)

COLS = [
    one('val', 'B<int>', 'B<T>', 'B<int>&', 'b'),
    one('cref', 'const B<int>&', 'const B<T>&', 'const B<int>&', 'cb'),
    one('cref_nc', 'const B<int>&', 'const B<T>&', 'B<int>&', 'b'),
    one('cref_prv', 'const B<int>&', 'const B<T>&', 'B<int>', 'B<int>()'),
    one('lref', 'B<int>&', 'B<T>&', 'B<int>&', 'b'),
    one('rref', 'B<int>&&', 'B<T>&&', 'B<int>', 'B<int>()'),
    one('qual', 'const B<int>*', 'const B<T>*', 'B<int>*', '&b'),
    one('base', 'const B<int>&', 'const B<T>&', 'const D&', 'cd'),
    pair('promo', 'int', 'short&', 'sh'),
    one('deleted', 'B<int>', 'B<T>', 'B<int>&', 'b', mode='del'),
    one('deleted_direct', 'B<int>', 'B<T>', 'B<int>&', 'b', mode='deldirect'),
    one('two_amb', 'B<int>', 'B<T>', 'const B<int>&', 'cb', mode='amb', two='const B<int>&'),
    one('two_con', 'B<int>', 'B<T>', 'B<int>&', 'b', mode='con'),
    one('lesscon', 'B<int>', 'B<T>', 'B<int>&', 'b', mode='less'),
    # finer cuts, plain call only
    one('val_const', 'B<int>', 'B<T>', 'const B<int>&', 'cb', plainonly=True),
    one('val_prv', 'B<int>', 'B<T>', 'B<int>', 'B<int>()', plainonly=True),
    one('val_xv', 'B<int>', 'B<T>', 'B<int>&&', 'static_cast<B<int>&&>(b)', plainonly=True),
    one('rref_xv', 'B<int>&&', 'B<T>&&', 'B<int>&&', 'static_cast<B<int>&&>(b)', plainonly=True),
    one('cref_xv', 'const B<int>&', 'const B<T>&', 'const B<int>&&', 'static_cast<const B<int>&&>(cb)', plainonly=True),
    pair('int_lv', 'int', 'int&', 'in', plainonly=True),
    pair('int_clv', 'int', 'const int&', 'cin_', plainonly=True),
    pair('int_lit', 'int', 'int', '0', plainonly=True),
    pair('int_cref_lv', 'const int&', 'int&', 'in', plainonly=True),
    pair('int_cref_lit', 'const int&', 'int', '0', plainonly=True),
    pair('array', 'int*', 'int(&)[3]', 'arr', plainonly=True),
    pair('string', 'const char*', 'const char(&)[2]', '"x"', plainonly=True),
    pair('function', 'int (*)(int)', 'int(&)(int)', 'fn', plainonly=True),
    pair('noexcept_fn', 'int (*)(int)', 'int(&)(int) noexcept', 'nfn', plainonly=True),
    pair('nullptr', 'decltype(nullptr)', 'decltype(nullptr)', 'nullptr', plainonly=True),
    pair('null_to_ptr', 'int*', 'decltype(nullptr)', 'nullptr', plainonly=True),
    pair('enum', 'E1', 'E1&', 'ev', plainonly=True),
    pair('enum_promo', 'int', 'E1&', 'ev', plainonly=True),
    pair('bitfield', 'int', 'int', 'bf.bits', plainonly=True),
    pair('int_to_long', 'long', 'int', '0', plainonly=True),
    pair('braced', 'B<int>', None, '{}', plainonly=True),
    pair('braced_int', 'int', None, '{0}', plainonly=True),
    pair('udc', 'UD', 'int', '0', plainonly=True),
    Col('ellipsis', ['B<int>', '...'], ['B<T>', '...'], [('B<int>&', 'b'), ('int', '0')], plainonly=True),
    Col('defarg_winner', ['B<int>', 'int = 0'], ['B<T>', 'int = 0'], [('B<int>&', 'b')], plainonly=True),
    Col('loser_worse_2nd', ['B<int>', 'int'], ['T', 'long'], [('B<int>&', 'b'), ('int', '0')], plainonly=True),
    Col('loser_unviable_2nd', ['B<int>', 'int'], ['T', 'int*'], [('B<int>&', 'b'), ('int', 'in')], plainonly=True),
]

def dep(a):
    ty, ex = a
    return f'static_cast<typename Id<X, {ty}>::t>({ex})'

class Ctx:
    """What a row needs from a column and a loser form."""
    def __init__(s, c, form):
        s.c, s.form = c, form
        s.args = list(c.args); s.pw = list(c.pw); s.pl = list(c.pl)
        if form == 'param' and c.name not in ('ellipsis', 'defarg_winner'):
            s.pw.append('K'); s.args.append(('K', 'K()'))
        s.sfinae = c.mode in ('del', 'amb')
        s.con = 'C1<T>' if c.mode == 'less' else None
    def a(s): return ', '.join(dep(x) if s.sfinae else x[1] for x in s.args)
    def winners(s, mk):
        """mk(params, tail, who) -> declaration text"""
        m = s.c.mode
        if m in ('del', 'deldirect'): return mk(s.pw, 'delete', 1)
        if m == 'amb': return mk(s.pw, '', 1) + '\n' + mk([s.c.two] + s.pw[1:], '', 1)
        if m == 'con': return mk(s.pw, 'con', 1) + '\n' + mk(s.pw, '', 3)
        return mk(s.pw, '', 1)

def fnbody(tail, who, ret='return 0;'):
    if tail == 'delete': return '= delete;'
    r = 'requires (sizeof(U) > 0) ' if tail == 'con' else ''
    return r + '{ who = %d; %s }' % (who, ret)

def finish(ctx, decls_w, decls_ctl, expr, stmt=None, want=None, ctl_expr=None, ctl_stmt=None):
    """Builds the four programs of a cell. expr is evaluated in main (or tested in a requires-expression)."""
    out = {}
    for k in ('friend', 'hard'):
        for ctl in (False, True):
            d = decls_ctl if ctl else decls_w
            e = ctl_expr if ctl and ctl_expr else expr
            st = ctl_stmt if ctl and ctl_stmt else stmt
            if ctx is not None and ctx.sfinae:
                m = f'template <class X> constexpr bool Ok = requires {{ {e}; }};\nint main() {{ who = Ok<int> ? 1 : 0; '
            else:
                m = f'int main() {{ {st if st else e + ";"} '
            out[('c' if ctl else '') + k] = prelude(k) + d + '\n' + m + END
    out['want'] = 0 if ctx is not None and ctx.sfinae else (want if want is not None else 1)
    return out

NA = lambda why: {'na': why}
UD = 'struct UD { UD(int) {} };\n'

# ---------------------------------------------------------------- calls
def row_plain(where):
    def f(c, form):
        x = Ctx(c, form)
        if form == 'param' and c.name in ('ellipsis', 'defarg_winner'): return NA('no parameter can follow')
        l = loser('f', x.pl, form, con=x.con)
        if c.mode == 'con':
            if where not in ('adl', 'qual'): return NA('a constrained non-template has to be a templated friend: found by ADL only')
            if where == 'qual': return NA('a constrained non-template friend is found by ADL only')
            mk = lambda p, t, w: 'friend int f(F, ' + ', '.join(p) + ') ' + fnbody(t, w)
            W = 'template <class U> struct F {\n' + x.winners(mk) + '\n};\n'
            W0 = 'template <class U> struct F {};\n'
            l = loser('f', ['F<int>'] + x.pl, form)
            return finish(x, W + l, W0 + l, f'f(F<int>(), {x.a()})')
        w = x.winners(lambda p, t, w: 'inline int f(' + ', '.join(p) + ') ' + fnbody(t, w))
        a = x.a()
        u = UD if c.name == 'udc' else ''
        if where == 'qual': return finish(x, f'{u}namespace M {{\n{w}\n{l}\n}}', f'{u}namespace M {{\n{l}\n}}', f'M::f({a})')
        if where == 'adl': return finish(x, f'{u}namespace N {{\n{w}\n{l}\n}}', f'{u}namespace N {{\n{l}\n}}', f'f({a})')
        if where in ('winner_adl', 'loser_adl'):
            nw, nl = ('N', 'M') if where == 'winner_adl' else ('M', 'N')
            # inside M: ordinary lookup finds M's f, ADL adds N's
            if x.sfinae:
                call = f'namespace M {{ template <class X> constexpr bool Ok = requires {{ f({a}); }}; }}'
                e = 'M::Ok<int>'
                r = {}
                for k in ('friend', 'hard'):
                    r[k] = prelude(k) + f'{u}namespace {nw} {{\n{w}\n}}\nnamespace {nl} {{\n{l}\n}}\n{call}\nint main() {{ who = {e}; ' + END
                    r['c' + k] = prelude(k) + f'{u}namespace {nl} {{\n{l}\n}}\n{call}\nint main() {{ who = {e}; ' + END
                r['want'] = 0
                return r
            call = f'namespace M {{ inline int use() {{ return f({a}); }} }}'
            return finish(x, f'{u}namespace {nw} {{\n{w}\n}}\nnamespace {nl} {{\n{l}\n}}\n{call}', f'{u}namespace {nl} {{\n{l}\n}}\n{call}', 'M::use()')
        if where == 'in_template_dep':
            if x.sfinae: return NA('the SFINAE columns are dependent calls already')
            if any(t[1].startswith('{') for t in x.args): return NA('a braced list has no dependent form')
            if c.name in ('array', 'string', 'function', 'noexcept_fn', 'bitfield', 'braced', 'braced_int') : return NA('covered by the non-dependent rows')
            da = ', '.join(dep(t) for t in x.args)
            call = f'template <class X> int use() {{ return f({da}); }}'
            return finish(x, f'{u}namespace N {{\n{w}\n{l}\n}}\n{call}', f'{u}namespace N {{\n{l}\n}}\n{call}', 'use<int>()')
        if where == 'in_template_nondep':
            if x.sfinae: return NA('a non-dependent failing call in a template is ill-formed')
            call = f'template <class X> int use() {{ return f({a}); }}'
            return finish(x, f'{u}namespace N {{\n{w}\n{l}\n}}\n{call}', f'{u}namespace N {{\n{l}\n}}\n{call}', 'use<int>()')
    return f

def row_member(kind):
    def f(c, form):
        x = Ctx(c, form); a = x.a()
        q = {'const_fn': ' const', 'const_obj': ' const', 'rref_fn': ' &&'}.get(kind, '')
        ws = ls = ''
        if kind in ('static_obj', 'static_qual', 'static_both'): ws = ls = 'static '
        if kind == 'static_winner': ws = 'static '
        if kind == 'static_loser': ls = 'static '
        name = {'call_op': 'operator()', 'subscript': 'operator[]', 'assign': 'operator='}.get(kind, 'f')
        if kind in ('subscript', 'assign') and len(x.args) != 1: return NA('one operand only')
        w = x.winners(lambda p, t, w: f'{ws}int {name}(' + ', '.join(p) + f'){q} ' + fnbody(t, w))
        l = loser(name, x.pl, form, quals=q, con=x.con, pre=ls)
        if ls:  # 'static' goes in front of auto / the return type
            pass
        head = 'template <class U> struct MT' if c.mode == 'con' else 'struct M'
        tail = '\nusing M = MT<int>;' if c.mode == 'con' else ''
        if kind == 'using':
            if c.mode == 'con': return NA('covered by the member rows')
            cls = lambda ww: f'struct M0 {{\nint f(int, int, int, int);\n{ww}\n}};\nstruct M : M0 {{ using M0::f;\n{l}\n}};'
        elif kind == 'this':
            if x.sfinae: return NA('same set as the member row; not written')
            cls = lambda ww: f'{head} {{\n{ww}\n{l}\nint use() {{ return f({a}); }}\n}};{tail}'
        else:
            cls = lambda ww: f'{head} {{\n{ww}\n{l}\n}};{tail}'
        obj = 'M m;' if kind != 'const_obj' else 'const M m{};'
        extra = '\nstruct DM : M {} dm;' if kind == 'derived_obj' else ''
        D = lambda ww: cls(ww) + f'\n{obj}{extra}'
        e = {'static_qual': f'M::f({a})', 'rvalue_obj': f'M().f({a})', 'rref_fn': f'M().f({a})', 'derived_obj': f'dm.f({a})',
             'this': 'm.use()', 'call_op': f'm({a})', 'subscript': f'm[{a}]', 'assign': f'm = {a}', 'arrow': f'(&m)->f({a})'}.get(kind, f'm.f({a})')
        if x.sfinae:  # the object expression has to be dependent too for nothing: the arguments are
            pass
        return finish(x, D(w), D(''), e)
    return f

# ---------------------------------------------------------------- operators
def row_binop(op, place, wop=None, lop=None, wrev=False, lrev=False, revcall=False):
    """l <op> ARG (revcall: ARG <op> l). place: winner, loser each n(on-member) or m(ember). wop/lop: the declared
    operators. wrev/lrev: the declaration takes (ARG, L) instead of (L, ARG)."""
    wop, lop = wop or op, lop or op
    def f(c, form):
        if len(c.args) != 1: return NA('one free operand only: the promotion column needs a second one for T')
        x = Ctx(c, 'x' if form == 'param' else form)
        if form == 'param':
            return NA('no further parameter; the operand itself is covered by row binop_param')
        bret = op in ('==', '!=', '<', '>') and wop not in ('<=>',)
        wr = 'int' if wop == '<=>' or op not in ('==', '!=', '<') else 'bool'
        lr = 'int' if lop == '<=>' or op not in ('==', '!=', '<') else 'bool'
        rb = {'bool': 'return false;', 'int': 'return 0;'}
        tmpl = c.mode == 'con'
        def wdecl(p, t, w):
            if place[0] == 'm': return f'{wr} operator{wop}({p[0]}) ' + fnbody(t, w, rb[wr])
            pp = [p[0], 'L&'] if wrev else ['L&', p[0]]
            return ('friend ' if tmpl else '') + f'{wr} operator{wop}({", ".join(pp)}) ' + fnbody(t, w, rb[wr])
        w = x.winners(wdecl)
        if tmpl: w = w.replace('L&', 'LT&')
        if place[1] == 'm': l = loser(f'operator{lop}', x.pl, form, ret=lr, rexpr=lr + '()', con=x.con)
        else:
            pp = [x.pl[0], 'L&'] if lrev else ['L&', x.pl[0]]
            l = loser(f'operator{lop}', pp, form, ret=lr, rexpr=lr + '()', con=x.con)
        def D(ww):
            inside = (ww if place[0] == 'm' or tmpl else '') + '\n' + (l if place[1] == 'm' else '')
            h = 'template <class U> struct LT' if tmpl else 'struct L'
            t = '\nusing L = LT<int>;' if tmpl else ''
            return (f'{h} {{\n{inside}\n}};{t}\n' + (ww if place[0] == 'n' and not tmpl else '') + '\n' + (l if place[1] == 'n' else '') + '\nL l;')
        a = x.a()
        e = f'(void)({a} {op} l)' if revcall else f'(void)(l {op} {a})'
        return finish(x, D(w), D(''), e)
    return f

def row_binop_param(place):
    """l + K(): the loser's operand is `typename Set<T>::type`, T from the other operand G<T>."""
    def f(c, form):
        if form != 'param' or c.name != 'val': return NA('only the parameter form')
        x = Ctx(c, 'x')
        wm = 'int operator+(K) { who = 1; return 0; }'
        G = lambda i: f'template <class U> struct G {{ {i} }};\nG<int> g;\n'
        wn = 'int operator+(G<int>&, K) { who = 1; return 0; }\n'
        ln = 'template <class T> int operator+(G<T>&, typename Set<T>::type) { who = 2; return 0; }\n'
        return finish(x, G(wm if place[0] == 'm' else '') + (wn if place[0] == 'n' else '') + ln, G('') + ln, 'g + K()')
    return f

def row_builtin(op, lop, enum):
    def f(c, form):
        if c.name != 'builtin': return NA('')
        if form == 'param': return NA('no further parameter')
        r = 'int' if lop == '<=>' else 'bool'
        l = loser(f'operator{lop}', ['T', 'T'], form, ret=r, rexpr=r + '()')
        inc = '#include <compare>\n' if op == '<=>' or lop == '<=>' else ''
        o = finish(None, l, l + '\nstruct Z {} z;', f'(void)({enum} {op} {enum})', ctl_expr=f'(void)(z {op} z)', want=0)
        for k in ('friend', 'hard', 'cfriend', 'chard'): o[k] = inc + o[k]
        return o
    return f

# object columns: (name, qualifier of both, object expression)
OBJ = [('lref', '', 'o'), ('cref', ' const', 'co'), ('cref_nc', ' const', 'o'), ('cref_prv', ' const', 'O()'),
       ('rval_noq', '', 'O()'), ('rref', ' &&', 'O()'), ('base', '', 'dob'), ('deleted', '', 'o'), ('lesscon', '', 'o'), ('two_con', '', 'o')]
OBJD = {k: (q, e) for k, q, e in OBJ}

def row_obj(name, use, ret='int', rexpr='int()', conv=False, stmt=None, worse=False, params='', expl='', rstmt=None):
    """A function whose only operand is the object. use/stmt hold %s for the object. conv: a conversion function."""
    def f(c, form):
        if c.name not in OBJD: return NA('only the object argument exists: the column is about a parameter')
        q, ob = OBJD[c.name]
        if form == 'param': return NA('no parameter')
        if conv and form == 'decltype': return NA('a conversion function has no trailing return type')
        rs = rstmt or f'return {rexpr};'
        def mk(tail, who, qq=q):
            b = fnbody(tail, who, rs)
            return (f'{expl}operator {ret}(){qq} ' if conv else f'{ret} {name}({params}){qq} ') + b
        w = {'deleted': mk('delete', 1), 'two_con': mk('con', 1) + '\n' + mk('', 3)}.get(c.name, mk('', 1))
        con = 'C1<T>' if c.name == 'lesscon' else None
        if conv:
            l = loser('operator T', [], form, ret='', rexpr='T()', quals=q, con=con, ctor=True, pre=expl, body='{ who = 2; return T(); }')
        else:
            l = loser(name, [params] if params else [], form, ret=ret, rexpr=rexpr, quals=q, tp='class T = int', con=con)
        tm = c.name == 'two_con'
        h, t = ('template <class U> struct OT', '\nusing O = OT<int>;') if tm else ('struct O', '')
        decl = lambda ww: f'{h} {{\n{ww}\n{l}\n}};{t}\nO o; const O co{{}}; struct DO : O {{}} dob;'
        wc = ''
        if worse:
            # control: the non-template is const-qualified, the template is not and wins on the object argument
            if q or ob == 'O()' : 
                if c.name not in ('cref_nc',): return_ctl = None
            wc = mk('', 1, ' const')
        x = type('X', (), {'sfinae': c.name == 'deleted'})()
        obx = f'static_cast<typename Id<X, O&>::t>(o)' if x.sfinae else ob
        if worse and c.name in ('cref', 'cref_nc', 'cref_prv', 'rref'):
            if c.name == 'rref': wc = mk('', 1, ' const &')
            else:  # both const: write the loser without const, use a non-const object
                l2 = l.replace(') const', ')')
                d2 = f'{h} {{\n{wc}\n{l2}\n}};{t}\nO o; const O co{{}}; struct DO : O {{}} dob;'
                return finish(x, decl(w), d2, use % ob if use else '', stmt=(stmt % ob) if stmt else None,
                              ctl_expr=(use % 'o') if use else None, ctl_stmt=(stmt % 'o') if stmt else None)
        if x.sfinae and not use: return NA('a statement cannot be tested in a requires-expression')
        return finish(x, decl(w), decl(wc), use % obx if use else '', stmt=(stmt % ob) if stmt else None)
    return f

def row_unary_mixed(place):
    """!q: winner member / loser free, winner free / loser member, both free."""
    def f(c, form):
        m = {'lref': ('', '&', 'q'), 'cref': (' const', ' const &', 'cq'), 'cref_nc': (' const', ' const &', 'q'), 'base': ('', '&', 'dq'),
             'rref': (' &&', '&&', 'Q<int>()'), 'val': (None, '', 'q')}
        if c.name not in m: return NA('not a reference or object form')
        if form == 'param': return NA('no parameter')
        q, r, ob = m[c.name]
        if q is None and place != 'nn': return NA('an object parameter is never by value')
        ty = lambda u: ('const ' if 'const' in r else '') + f'Q<{u}>' + r.replace(' const ', '')
        wm = f'int operator!(){q or ""} {{ who = 1; return 0; }}'
        wn = f'int operator!({ty("int")}) {{ who = 1; return 0; }}'
        lm = loser('operator!', [], form, quals=q or '', tp='class T = int')
        ln = loser('operator!', [ty('T')], form)
        G = lambda a, bb: f'template <class U> struct Q {{\n{a}\n{lm if place[1] == "m" else ""}\n}};\nQ<int> q; const Q<int> cq{{}}; struct DQ : Q<int> {{}} dq;\n{bb}\n{ln if place[1] == "n" else ""}'
        return finish(None, G(wm, '') if place[0] == 'm' else G('', wn), G('', ''), f'(void)!{ob}')
    return f

# ---------------------------------------------------------------- constructors
def row_ctor(kind):
    def f(c, form):
        x = Ctx(c, form); a = x.a()
        if form == 'decltype': return NA('a constructor has no return type')
        single = kind in ('copy_init', 'argument', 'static_cast', 'return')
        if single and len(c.args) != 1: return NA('one initializer only')
        pw, pl, args = x.pw, x.pl, x.args
        if single and form == 'param':
            a = dep(args[0]) if x.sfinae else args[0][1]
            x.pw = [x.pw[0], 'K = {}']
        w = x.winners(lambda p, t, w: 'X(' + ', '.join(p) + ') ' + fnbody(t, w, '').replace('{ who', '{ who'))
        l = loser('X', c.pl, form, ctor=True, body='{ who = 2; }', con=x.con, defarg=single)
        tm = c.mode == 'con'
        h, t = ('template <class U> struct XT', '\nusing X = XT<int>;') if tm else ('struct X', '')
        if tm: w, l2 = w.replace('X(', 'XT('), l.replace('X(', 'XT(')
        else: l2 = l
        cls = lambda ww: f'{h} {{\n{ww}\n{l2}\n}};{t}'
        post = ''
        st = None
        nm = 'V'
        e = f'X({a})' if len(x.args) > 1 and not single else f'X({a})'
        if x.sfinae:
            body = {'paren': f'X({a})', 'cast': f'X({a})', 'list': f'X{{{a}}}', 'copy_init': f'take({a})', 'copy_list': f'take({{{a}}})', 'new': f'new X({a})',
                    'argument': f'take({a})', 'static_cast': f'static_cast<X>({a})', 'inherited': f'DX({a})'}.get(kind)
            if body is None: return NA('a definition cannot be tested in a requires-expression')
            if kind in ('copy_init', 'copy_list', 'argument'): post = '\nvoid take(X) {}' + ('' if True else '')
            e = body
            if form == 'param' and kind == 'copy_list': pass
        else:
            v = f'({a})' if len(x.args) > 1 and not single else f'(({a}))' if not a.startswith('{') else f'({a})'
            st = {'paren': f'X v{v};', 'cast': f'(void)X{v};', 'list': f'X v{{{a}}};', 'copy_init': f'X v = {a};', 'copy_list': f'X v = {{{a}}};',
                  'new': f'(void)new X{v};', 'argument': f'take({a});', 'static_cast': f'(void)static_cast<X>({a});', 'base_init': 'DX v;', 'mem_init': 'DX v;',
                  'inherited': f'DX v{v};', 'inherited_loser': f'DX v{v};', 'return': '(void)mk();'}[kind]
            post = {'argument': '\nvoid take(X) {}', 'base_init': f'\nstruct DX : X {{ DX() : X{v} {{}} }};', 'mem_init': f'\nstruct DX {{ X x; DX() : x{v} {{}} }};',
                    'return': f'\nX mk() {{ return {a}; }}'}.get(kind, '')
        if kind == 'inherited': post = '\nstruct DX : X { using X::X; };'
        if kind == 'inherited_loser':
            if tm: return NA('covered by the other constructor rows')
            mkd = lambda ww: f'struct X {{ X() {{}}\n{l2}\n}};\nstruct DX : X {{ using X::X;\n{ww}\n}};'
            return finish(x, mkd(w.replace('X(', 'DX(')), mkd(''), e, stmt=st)
        return finish(x, cls(w) + post, cls('') + post, e, stmt=st)
    return f

CPC = {'cref': ('const %s&', 'cx'), 'cref_nc': ('const %s&', 'x'), 'lref': ('%s&', 'x'), 'rref': ('%s&&', 'static_cast<{T}&&>(x)'),
       'cref_xv': ('const %s&', 'static_cast<{T}&&>(x)'), 'base': ('const %s&', 'dx'), 'deleted': ('const %s&', 'cx'), 'lesscon': ('const %s&', 'cx')}
def row_copying(kind):
    """The winner is the copy / move member of X<int>, the loser a template taking X<T>; control: source X<long>."""
    asg = kind == 'assign'
    def f(c, form):
        nm = 'cref_xv' if c.name == 'cref_prv' else c.name
        if nm not in CPC: return NA('no such copy / move member')
        if form == 'decltype' and not asg: return NA('a constructor has no return type')
        if form == 'param' and asg: return NA('one operand only')
        p, src = CPC[nm]
        con = 'C1<T>' if nm == 'lesscon' else None
        dl = nm == 'deleted'
        if asg:
            w = f'X& operator=({p % "X"}) ' + ('= delete;' if dl else '{ who = 1; return *this; }')
            l = loser('operator=', [p % 'X<T>'], form, ret='X&', rexpr='*(X*)0', body='{ who = 2; return *this; }', con=con)
        else:
            w = f'X({p % "X"}) ' + ('= delete;' if dl else '{ who = 1; }')
            l = loser('X', [p % 'X<T>'], form, ctor=True, body='{ who = 2; }', defarg=True, con=con)
        def D(t, dep_):
            return (f'template <class U> struct X {{ X() {{}}\n{w}\n{l}\n}};\nX<{t}> x; const X<{t}> cx; struct DX : X<{t}> {{}} dx; X<int> y;\nvoid take(X<int>) {{}}')
        xx = type('X', (), {'sfinae': dl})()
        def E(t):
            s = src.replace('{T}', f'X<{t}>')
            if dl: s = f'static_cast<typename Id<X, const ::X<{t}>&>::t>(cx)'
            G = '::' if dl else ''
            return {'direct': (f'{G}X<int>({s})', f'X<int> v({s});'), 'copy_init': (f'take({s})', f'X<int> v = {s};'), 'list': (f'{G}X<int>{{{s}}}', f'X<int> v{{{s}}};'),
                    'argument': (f'take({s})', None), 'assign': (f'y = {s}', None)}[kind]
        a, b_ = E('int'), E('long')
        r = finish(xx, D('int', 0), D('long', 1), a[0], stmt=None if dl else a[1], ctl_expr=b_[0], ctl_stmt=b_[1])
        return r
    return f

def row_special(kind):
    """The set is formed by a defaulted / implicit special member of W for its member X<int>."""
    def f(c, form):
        ok = {'copy': ('cref', 'lref', 'deleted', 'lesscon'), 'copy_implicit': ('cref', 'lesscon', 'deleted'), 'move': ('rref', 'cref_prv'), 'copy_assign': ('cref', 'deleted', 'lesscon'),
              'move_assign': ('rref',), 'copy_base': ('cref',), 'default': ('zero',), 'equality': ('cref',)}[kind]
        if c.name not in ok: return NA('this special member looks up another conversion')
        if form == 'param' and kind in ('copy_assign', 'move_assign', 'default', 'equality'): return NA('no further parameter')
        if form == 'decltype' and kind not in ('copy_assign', 'move_assign', 'equality'): return NA('a constructor has no return type')
        dl = c.name == 'deleted'
        con = 'C1<T>' if c.name == 'lesscon' else None
        p = {'cref': 'const %s&', 'lref': '%s&', 'rref': '%s&&', 'cref_prv': 'const %s&'}.get(c.name, 'const %s&')
        if kind == 'default':
            w, l = 'X() { who = 1; }', loser('X', [], form, ctor=True, body='{ who = 2; }', tp='class T = int')
            D = lambda ww: f'template <class U> struct X {{\n{ww}\n{l}\n}};\nstruct W {{ X<int> x; W() = default; }};'
            return finish(None, D(w), D(''), '', stmt='W v; (void)v;')
        if kind == 'equality':
            w = 'friend bool operator==(const X& a, const X& b) { who = 1; return true; }'
            l = loser('operator==', ['const X<T>&', 'const X<T>&'], form, ret='bool', rexpr='bool()')
            D = lambda ww: f'template <class U> struct X {{\n{ww}\n}};\n{l}\nstruct W {{ X<int> x; bool operator==(const W&) const = default; }};\nconst W w1{{}}, w2{{}};'
            return finish(None, D(w), D(''), '(void)(w1 == w2)')
        asg = 'assign' in kind
        if asg:
            w = f'X& operator=({p % "X"}) ' + ('= delete;' if dl else '{ who = 1; return *this; }')
            mkl = lambda pp: loser('operator=', [pp % 'X<T>'], form, ret='X&', rexpr='*(X*)0', body='{ who = 2; return *this; }', con=con)
        else:
            w = f'X({p % "X"}) ' + ('= delete;' if dl else '{ who = 1; }')
            mkl = lambda pp: loser('X', [pp % 'X<T>'], form, ctor=True, body='{ who = 2; }', defarg=True, con=con)
        wsig = {'copy': 'W() {} W(const W&) = default;', 'copy_implicit': '', 'copy_base': 'W() {} W(const W&) = default;', 'move': 'W() {} W(W&&) = default;',
                'copy_assign': 'W() {} W& operator=(const W&) = default;', 'move_assign': 'W() {} W& operator=(W&&) = default;'}[kind]
        if c.name == 'lref': wsig = 'W() {} W(W&) = default;'
        src = {'copy': 'cw', 'copy_implicit': 'cw', 'copy_base': 'cw', 'copy_assign': 'cw', 'move': 'static_cast<W&&>(w)', 'move_assign': 'static_cast<W&&>(w)'}[kind]
        if c.name == 'lref': src = 'w'
        # the implicit move members of X must not appear
        def D(ww, ll, mut=''):
            mem = f'struct W : X<int> {{ {wsig} }};' if kind == 'copy_base' else f'struct W {{ {mut}X<int> x; {wsig} }};'
            extra = 'X(const X&) {} ' if asg else ''
            return f'template <class U> struct X {{ X() {{}} {extra}\n{ww}\n{ll}\n}};\n{mem}\nW w; const W cw{{}}; W y;'
        # control: the template's reference fits better than the copy member's
        if kind in ('move', 'move_assign'):
            cw_ = w.replace('X&&', 'const X&') if '&&' in w else w
            ctl = D(cw_, mkl('%s&&'))
        elif c.name == 'lref':
            ctl = D(w.replace('X(X&)', 'X(const X&)'), mkl('%s&'))
        elif kind == 'copy_base': ctl = None
        else: ctl = D('X& operator=(const X&) { who = 1; return *this; }' if asg else 'X(const X&) { who = 1; }', mkl('%s&'), 'mutable ')
        xx = type('X', (), {'sfinae': dl})()
        if dl:
            e = '::W(static_cast<typename Id<X, const ::W&>::t>(cw))' if not asg else 'static_cast<typename Id<X, ::W&>::t>(y) = cw'
            return finish(xx, D(w, mkl(p)), ctl, e)
        st = f'W v({src}); (void)v;' if not asg else f'y = {src};'
        r = finish(xx, D(w, mkl(p)), ctl or D(w, mkl(p)), '', stmt=st)
        if ctl is None: r['cfriend'] = r['chard'] = None
        return r
    return f

# ---------------------------------------------------------------- the rest
def row_ctad(kind):
    def f(c, form):
        x = Ctx(c, form); a = x.a()
        if c.mode == 'con': return NA('a non-template guide cannot be constrained')
        if form == 'noexcept': return NA('a deduction guide has no exception specification')
        if kind == 'copy_init' and len(x.args) != 1: return NA('one initializer only')
        X_ = 'template <class U> struct X { template <class... A> X(A&&...) {} };\ntemplate <class U> int tag(const X<U>&) { return 2; }\ninline int tag(const X<int>&) { return 1; }\n'
        def g(p, t, w): return ('X(' + ', '.join(p) + ') -> X<int>;') if t != 'delete' else 'X(' + ', '.join(p) + ') -> X<int> = delete;'
        w = x.winners(g)
        pl = list(c.pl) + (['typename Set<T>::type'] if form == 'param' else [])
        tl = 'class T' + (', class = typename Set<T>::type' if form == 'targ' else '')
        rq = [r for r in (x.con, '(sizeof(Set<T>) > 0)' if form == 'requires' else None) if r]
        r = (' requires ' + ' && '.join(rq)) if rq else ''
        res = 'X<decltype(sizeof(Set<T>), char())>' if form == 'decltype' else 'X<char>'
        l = f'template <{tl}>{r} X({", ".join(pl)}) -> {res};'
        if c.mode in ('del', 'deldirect'):
            return NA('a deduction guide cannot be deleted')
        if x.sfinae: e, st = (f'::X({a})', None) if kind == 'paren' else (f'::X{{{a}}}', None) if kind == 'list' else (None, None)
        else: e, st = '', {'paren': f'X v(({a})); who = tag(v);' if len(x.args) == 1 else f'X v({a}); who = tag(v);', 'list': f'X v{{{a}}}; who = tag(v);', 'copy_init': f'X v = {a}; who = tag(v);'}[kind]
        if x.sfinae and e is None: return NA('a definition cannot be tested in a requires-expression')
        return finish(x, X_ + w + '\n' + l, X_ + l, e, stmt=st)
    return f

def row_ctad_implicit(c, form):
    if c.name != 'val' or form not in ('param', 'requires'): return NA('only `val`; the implicit guide carries parameters and a trailing requires-clause')
    if form == 'param':
        prim, sig, args = 'X(B<U>, typename Set<U>::type) {}', 'X(B<int>, K)', 'b, K()'
    else:
        prim, sig, args = 'X(B<U>, K) requires (sizeof(Set<U>) > 0) {}', 'X(B<int>, K)', 'b, K()'
    X_ = f'template <class U> struct X {{ {prim} }};\ntemplate <> struct X<void> {{ X(B<int>, K) {{}} }};\ntemplate <class U> int tag(const X<U>&) {{ return 2; }}\ninline int tag(const X<void>&) {{ return 1; }}\n'
    return finish(None, X_ + sig + ' -> X<void>;', X_, '', stmt=f'X v({args}); who = tag(v);')

def row_range(c, form):
    if c.name not in ('val', 'cref', 'cref_nc', 'cref_prv', 'lref', 'base', 'deleted', 'lesscon', 'two_con', 'deleted_direct'): return NA('begin / end get the range as an lvalue only')
    if form == 'param': return NA('no further parameter')
    if c.name == 'deleted': return NA('a statement cannot be tested in a requires-expression; see deleted_direct')
    if c.name == 'two_con': return NA('covered by the plain call row (ADL)')
    x = Ctx(c, form)
    w = x.winners(lambda p, t, w: 'inline int* begin(' + ', '.join(p) + ') ' + fnbody(t, w, 'return nullptr;'))
    l = loser('begin', c.pl, form, ret='int*', rexpr='(int*)nullptr', con=x.con)
    e = 'inline int* end(const B<int>&) { return nullptr; }'
    return finish(x, f'namespace N {{\n{w}\n{l}\n{e}\n}}', f'namespace N {{\n{l}\n{e}\n}}', '', stmt=f'for (int i : {x.a()}) (void)i;')

def row_addr(kind):
    def f(c, form):
        if c.name not in ('val', 'noexcept_fn', 'deleted', 'lesscon'): return NA('no conversion sequence: the types match or not')
        x = Ctx(c, form)
        wn = ' noexcept' if c.name == 'noexcept_fn' else ''
        ps = ['B<int>'] + (['K'] if form == 'param' else [])
        l = loser('f', ['B<T>'], form, con=x.con)
        if l and wn and form == 'noexcept': pass
        ty = 'int (*)(' + ', '.join(ps) + ')'
        call = '(' + ', '.join(['b', 'K()'][:len(ps)]) + ')'
        dl = c.name == 'deleted'
        mem = kind == 'member'
        if mem:
            ty = ty.replace('(*)', '(M::*)')
            w = f'int f({", ".join(ps)}){wn} ' + ('= delete;' if dl else '{ who = 1; return 0; }')
            D = lambda ww: f'struct M {{\n{ww}\n{l}\n}} m;'
            e = {0: f'(m.*static_cast<{ty}>(&M::f)){call}'}[0]
            e_dl = f'static_cast<typename Id<X, {ty}>::t>(&M::f)'
        else:
            w = f'inline int f({", ".join(ps)}){wn} ' + ('= delete;' if dl else '{ who = 1; return 0; }')
            D = lambda ww: f'{ww}\n{l}\nint take({ty.replace("(*)", "(*p)")}) {{ return p{call}; }}'
            e = {'init': None, 'argument': 'take(f)', 'cast': f'static_cast<{ty}>(&f){call}'}[kind]
            e_dl = 'take(f)' if kind == 'argument' else f'static_cast<typename Id<X, {ty}>::t>(&f)'
        xx = type('X', (), {'sfinae': dl})()
        if dl:
            if kind == 'argument': return NA('not dependent')
            return finish(xx, D(w), D(''), e_dl)
        st = f'{ty.replace("(*)", "(*p)")} = f; p{call};' if kind == 'init' else None
        return finish(xx, D(w), D(''), e, stmt=st)
    return f

def row_zero(kind):
    """No argument at all."""
    def f(c, form):
        if c.name != 'zero': return NA('')
        if form == 'param': return NA('no parameter')
        if kind == 'call':
            l = loser('f', [], form, tp='class T = int')
            return finish(None, 'inline int f() { who = 1; return 0; }\n' + l, l, 'f()')
        if form == 'decltype': return NA('a constructor has no return type')
        l = loser('X', [], form, ctor=True, body='{ who = 2; }', tp='class T = int')
        st = {'ctor': 'X v; (void)v;', 'ctor_value': '(void)X();', 'ctor_list': 'X v{}; (void)v;'}[kind]
        return finish(None, f'struct X {{\nX() {{ who = 1; }}\n{l}\n}};', f'struct X {{\n{l}\n}};', '', stmt=st)
    return f

ROWS = {}
for w in ('adl', 'qual', 'loser_adl', 'winner_adl', 'in_template_dep', 'in_template_nondep'): ROWS['plain.' + w] = row_plain(w)
ROWS['plain.zero_args'] = row_zero('call')
PLAIN = list(ROWS)
for k in ('object', 'const_fn', 'const_obj', 'rvalue_obj', 'rref_fn', 'derived_obj', 'arrow', 'this', 'using'): ROWS['member.' + k] = row_member(k)
ROWS['member.no_args'] = row_obj('f', '%s.f()')
for k in ('static_obj', 'static_qual', 'static_winner', 'static_loser'): ROWS['static.' + k[7:]] = row_member(k)
ROWS['op.()'] = row_member('call_op'); ROWS['op.[]'] = row_member('subscript'); ROWS['op.='] = row_member('assign')
for op in ('+', '=='):
    for pl in ('nn', 'mn', 'nm', 'mm'): ROWS[f'op.{op}.{pl}'] = row_binop(op, pl)
ROWS['op.+param.nn'] = row_binop_param('nn'); ROWS['op.+param.mn'] = row_binop_param('mn')
for pl in ('nn', 'mn', 'nm', 'mm'):
    ROWS[f'op.!=.win!=.lose==.{pl}'] = row_binop('!=', pl, '!=', '==')
    ROWS[f'op.!=.win==.lose!=.{pl}'] = row_binop('!=', pl, '==', '!=')
    ROWS[f'op.<.win<.lose<=>.{pl}'] = row_binop('<', pl, '<', '<=>')
    ROWS[f'op.<.win<=>.lose<.{pl}'] = row_binop('<', pl, '<=>', '<')
for pl in ('nn', 'mn'):
    ROWS[f'op.==.win_reversed.{pl}'] = row_binop('==', pl, wrev=False, lrev=True, revcall=True)
    ROWS[f'op.==.lose_reversed.{pl}'] = row_binop('==', pl, wrev=False, lrev=True)
for pl in ('nn', 'mn', 'nm'): ROWS['op.!.' + pl] = row_unary_mixed(pl)
ROWS['op.!.mm'] = row_obj('operator!', '(void)!%s')
ROWS['op.->'] = row_obj('operator->', '(void)%s->z', ret='Z*', rexpr='&zz')
for op, lop in (('==', '=='), ('!=', '!='), ('!=', '=='), ('<', '<'), ('<', '<=>'), ('<=>', '<=>')):
    for en, v in (('enum', 'ev'), ('enum_class', 'fv')): ROWS[f'op.{op}.builtin_{en}.lose{lop}'] = row_builtin(op, lop, v)
for k in ('paren', 'cast', 'list', 'copy_init', 'copy_list', 'new', 'argument', 'static_cast', 'return', 'base_init', 'mem_init', 'inherited', 'inherited_loser'): ROWS['ctor.' + k] = row_ctor(k)
for k in ('ctor', 'ctor_value', 'ctor_list'): ROWS['ctor.zero_args.' + k] = row_zero(k)
for k in ('direct', 'copy_init', 'list', 'argument', 'assign'): ROWS['copying.' + k] = row_copying(k)
ROWS['conv.int'] = row_obj('', None, conv=True, stmt='int i = %s; (void)i;')
ROWS['conv.int_cast'] = row_obj('', '(void)static_cast<int>(%s)', conv=True)
ROWS['conv.class_copy'] = row_obj('', 'takeb(%s)', ret='B<int>', rexpr='B<int>()', conv=True)
ROWS['conv.class_direct'] = row_obj('', None, ret='B<int>', rexpr='B<int>()', conv=True, stmt='B<int> t(%s); (void)t;')
ROWS['conv.if_bool'] = row_obj('', None, ret='bool', rexpr='false', conv=True, stmt='if (%s) {}', expl='explicit ')
ROWS['conv.not'] = row_obj('', '(void)!%s', ret='bool', rexpr='false', conv=True)
ROWS['conv.and'] = row_obj('', '(void)(%s && true)', ret='bool', rexpr='false', conv=True)
ROWS['conv.plus'] = row_obj('', '(void)(%s + 1)', conv=True)
ROWS['ctx.switch'] = row_obj('', None, conv=True, stmt='switch (%s) { default:; }', worse=True)
ROWS['ctx.new_bound'] = row_obj('', '(void)new char[%s]', ret='int', rexpr='1', conv=True, worse=True)
ROWS['ctx.delete'] = row_obj('', 'delete %s', ret='int*', rexpr='nullptr', conv=True, worse=True)
for k in ('paren', 'list', 'copy_init'): ROWS['ctad.' + k] = row_ctad(k)
ROWS['ctad.implicit_guide'] = row_ctad_implicit
ROWS['range.adl_begin'] = row_range
ROWS['range.member_begin'] = row_obj('begin', None, ret='int*', rexpr='(int*)nullptr', stmt='for (int i : %s) (void)i;')
for k in ('init', 'argument', 'cast', 'member'): ROWS['addr.' + k] = row_addr(k)
for k in ('copy', 'copy_implicit', 'copy_base', 'move', 'copy_assign', 'move_assign', 'default', 'equality'): ROWS['special.' + k] = row_special(k)

ONLY = {'builtin': Col('builtin', [], [], []), 'zero': Col('zero', [], [], []), 'rval_noq': Col('rval_noq', [], [], [])}
CD = {c.name: c for c in COLS}
def cols_of(row):
    if 'builtin_' in row: return [ONLY['builtin']]
    if 'zero' in row or row == 'special.default': return [ONLY['zero']]
    cs = [c for c in COLS if not c.plainonly or row.startswith('plain.')]
    if row.startswith('addr.'): cs.append(CD['noexcept_fn'])
    if row in ('member.no_args', 'op.!.mm', 'op.->', 'range.member_begin') or row.startswith(('conv.', 'ctx.')): cs.append(ONLY['rval_noq'])
    return cs

EXTRA = {'op.->': 'struct Z { int z; } zz;\n', 'conv.class_copy': 'void takeb(B<int>) {}\n'}

def cells(prefix=''):
    for rn, rf in ROWS.items():
        if not rn.startswith(prefix): continue
        for c in cols_of(rn):
            for form in FORMS:
                r = rf(c, form)
                r.update(row=rn, col=c.name, loser=form, id=f'{rn}|{c.name}|{form}')
                if 'na' not in r:
                    for k in ('friend', 'hard', 'cfriend', 'chard'):
                        if r.get(k) and rn in EXTRA: r[k] = r[k].replace('int who;\n', 'int who;\n' + EXTRA[rn], 1)
                    if c.mode == 'deldirect': r['friend'] = None; r['want'] = None
                yield r

if __name__ == '__main__':
    import sys, collections
    n = collections.Counter()
    for r in cells(sys.argv[1] if len(sys.argv) > 1 else ''):
        n[(r['row'], 'na' if 'na' in r else 'cell')] += 1
        if len(sys.argv) > 2 and r['id'] == sys.argv[2]: print(r.get(sys.argv[3] if len(sys.argv) > 3 else 'friend', r.get('na')))
    if len(sys.argv) < 3:
        for (a, b_), v in n.items():
            if b_ == 'cell': print(a, v)
        print('cells', sum(v for k, v in n.items() if k[1] == 'cell'), 'na', sum(v for k, v in n.items() if k[1] == 'na'))
