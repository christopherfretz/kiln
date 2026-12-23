import os
T='$B/wp-5610-probes/t/'; D={}
def a(n,s): D[n]=s.strip('\n')+'\n'
USE='\nbool use(const L& a, const L& b) { return a %s b; }\nint main() {}'
OP={'ne':('!=','bool','=='),'lt':('<','std::strong_ordering','<=>'),'ge':('>=','std::strong_ordering','<=>')}
C='#include <compare>\n'
for k,(o,rt,p) in OP.items():
    U=USE%o
    m=f'bool operator{o}(const L&) const = default;'
    fr=f'friend bool operator{o}(const L&, const L&) = default;'
    a(f'd01_{k}_none_in',C+f'struct L {{ int v; {m} }};'+U)
    a(f'd01_{k}_none_friend',C+f'struct L {{ int v; {fr} }};'+U)
    a(f'd01_{k}_none_out',C+f'struct L {{ int v; bool operator{o}(const L&) const; }};\nbool L::operator{o}(const L&) const = default;'+U)
    a(f'd01_{k}_none_nonmem',C+f'struct L {{ int v; friend bool operator{o}(const L&, const L&); }};\nbool operator{o}(const L&, const L&) = default;'+U)
    a(f'd02_{k}_samename_nonmember',C+f'struct L; {rt} operator{p}(const L&, const L&); bool operator{o}(const L&, const L&);\nstruct L {{ int v; {m} }};\nbool g(const L& a, const L& b) {{ return a.operator{o}(b); }}\nint main() {{}}')
    a(f'd02_{k}_samename_only',C+f'struct L; bool operator{o}(const L&, const L&);\nstruct L {{ int v; {m} }};\nbool g(const L& a, const L& b) {{ return a.operator{o}(b); }}\nint main() {{}}')
    a(f'd02_{k}_samename_after_primary',C+f'struct L; bool operator{o}(const L&, const L&); {rt} operator{p}(const L&, const L&);\nstruct L {{ int v; {m} }};\nbool g(const L& a, const L& b) {{ return a.operator{o}(b); }}\nint main() {{}}')
    a(f'd03_{k}_ambig_member_nonmember',C+f'struct L; {rt} operator{p}(const L&, const L&);\nstruct L {{ int v; {rt} operator{p}(const L&) const; {m} }};'+U)
    a(f'd03_{k}_ambig_member_friend',C+f'struct L {{ int v; {rt} operator{p}(const L&) const; friend {rt} operator{p}(const L&, const L&); {fr} }};'+U)
    a(f'd04_{k}_ambig_two_ns',C+f'namespace n {{ struct L; }}\nnamespace m {{ struct B {{ int v; }}; {rt} operator{p}(const n::L&, const n::L&); }}\nnamespace n {{ {rt} operator{p}(const L&, const L&);\nstruct L : m::B {{ {m} }}; }}\nusing n::L;'+U)
    a(f'd05_{k}_private_base',C+f'struct B {{ int v; private: {rt} operator{p}(const B&) const; }};\nstruct L : B {{ {m} }};'+U)
    a(f'd05_{k}_protected_base',C+f'struct B {{ int v; protected: {rt} operator{p}(const B&) const; }};\nstruct L : B {{ {m} }};'+U)
    a(f'd05_{k}_private_base_nonmember_too',C+f'struct L; struct B {{ int v; private: {rt} operator{p}(const B&) const; }};\n{rt} operator{p}(const B&, const L&);\nstruct L : B {{ {m} }};'+U)
    a(f'd06_{k}_deleted_nonmember',C+f'struct L; {rt} operator{p}(const L&, const L&) = delete;\nstruct L {{ int v; {m} }};'+U)
    a(f'd06_{k}_deleted_hidden',C+f'struct L {{ int v; friend {rt} operator{p}(const L&, const L&) = delete; {fr} }};'+U)
    a(f'd06_{k}_deleted_member',C+f'struct L {{ int v; {rt} operator{p}(const L&) const = delete; {fr} }};'+U)
    a(f'd07_{k}_int_nonmember',C+f'struct L; int operator{p}(const L&, const L&);\nstruct L {{ int v; {m} }};'+U)
    a(f'd07_{k}_int_member',C+f'struct L {{ int v; int operator{p}(const L&) const; {fr} }};'+U)
    a(f'd07_{k}_struct_nonmember',C+f'struct L; struct X {{}}; X operator{p}(const L&, const L&);\nstruct L {{ int v; {m} }};'+U)
    a(f'd07_{k}_booltype_nonmember',C+f'struct L; struct X {{ operator bool() const; }}; X operator{p}(const L&, const L&);\nstruct L {{ int v; {m} }};'+U)
    a(f'd07_{k}_void_nonmember',C+f'struct L; void operator{p}(const L&, const L&);\nstruct L {{ int v; {m} }};'+U)
    a(f'd09_{k}_wrong_return',C+f'struct L; {rt} operator{p}(const L&, const L&);\nstruct L {{ int v; int operator{o}(const L&) const = default; }};\nint main() {{}}')
    a(f'd10_{k}_conversion_only',C+f'struct L {{ int v; operator int() const; {m} }};'+U)
    a(f'd10_{k}_conversion_and_nonmember',C+f'struct L; {rt} operator{p}(const L&, const L&);\nstruct L {{ int v; operator int() const; {m} }};'+U)
    a(f'd11_{k}_constexpr_from_nonconstexpr',C+f'struct L; {rt} operator{p}(const L&, const L&);\nstruct L {{ int v; constexpr {m} }};'+U)
    a(f'd12_{k}_nonconst_params_only',C+f'struct L; {rt} operator{p}(L&, L&);\nstruct L {{ int v; {m} }};'+U)
    a(f'd13_{k}_declared_after',C+f'struct L {{ int v; {m} }};\n{rt} operator{p}(const L&, const L&);'+U)
    a(f'd14_{k}_heterogeneous_ambig',C+f'struct L; struct A {{ A(const L&); }}; {rt} operator{p}(const L&, A);\nstruct L {{ int v; {m} }};'+U)
    a(f'd15_{k}_constraint_fails',C+f'struct L; template <class T> requires (sizeof(T) > 1000) {rt} operator{p}(const T&, const T&);\nstruct L {{ int v; {m} }};'+U)
    a(f'd16_{k}_worse_samename_base',C+f'struct B {{ int v; }}; struct L; bool operator{o}(const B&, const B&); {rt} operator{p}(const L&, const L&);\nstruct L : B {{ {m} }};'+U)
    a(f'd17_{k}_better_samename',C+f'struct B {{ int v; }}; struct L; bool operator{o}(const L&, const L&); {rt} operator{p}(const B&, const B&);\nstruct L : B {{ {m} }};\nbool g(const L& a, const L& b) {{ return a.operator{o}(b); }}\nint main() {{}}')
    a(f'd18_{k}_hidden_by_inner_ns',C+f'namespace n {{ struct L; }}\n{rt} operator{p}(const n::L&, const n::L&);\nnamespace n {{ struct Q {{}}; {rt} operator{p}(Q, Q);\nstruct L {{ int v; {m} }}; }}\nusing n::L;'+U)
    a(f'd19_{k}_unused',C+f'struct L; {rt} operator{p}(const L&, const L&);\nstruct L {{ int v; {m} }};\nint main() {{}}')
    a(f'd19_{k}_unused_friend_member',C+f'struct L {{ int v; {rt} operator{p}(const L&) const; {fr} }};\nint main() {{}}')
    a(f'd19_{k}_unused_none',C+f'struct L {{ int v; {m} }};\nint main() {{}}')
    a(f'd20_{k}_byvalue_nonconst_member',C+f'struct L {{ int v; {rt} operator{p}(L&); friend bool operator{o}(L, L) = default; }};'+U)
    a(f'd21_{k}_noexcept',C+f'struct L; {rt} operator{p}(const L&, const L&) noexcept; struct K; {rt} operator{p}(const K&, const K&);\nstruct L {{ int v; {m} }};\nstruct K {{ int v; bool operator{o}(const K&) const = default; }};\nextern L l; extern K k;\nstatic_assert(noexcept(l {o} l)); static_assert(!noexcept(k {o} k));\nint main() {{}}')
    e='true' if p=='==' else 'std::strong_ordering::equal'
    a(f'd22_{k}_constexpr',C+f'struct L; constexpr {rt} operator{p}(const L&, const L&); struct K; {rt} operator{p}(const K&, const K&);\nstruct L {{ int v; {m} }};\nconstexpr {rt} operator{p}(const L&, const L&) {{ return {e}; }}\nstruct K {{ int v; bool operator{o}(const K&) const = default; }};\nconstexpr L l{{1}}; constexpr K q{{1}};\nstatic_assert((l {o} l) == {"false" if o in ("!=","<") else "true"});\nconstexpr bool z = q {o} q;\nint main() {{}}')
    a(f'd23_{k}_ct_none',C+f'template <class T> struct S {{ T v; bool operator{o}(const S&) const = default; }}; using L = S<int>;'+U)
    a(f'd23_{k}_ct_ambig',C+f'template <class T> struct S; template <class T> {rt} operator{p}(const S<T>&, const S<T>&);\ntemplate <class T> struct S {{ T v; {rt} operator{p}(const S&) const; friend bool operator{o}(const S&, const S&) = default; }}; using L = S<int>;'+U)
    a(f'd23_{k}_ct_deleted',C+f'template <class T> struct S {{ T v; {rt} operator{p}(const S&) const = delete; friend bool operator{o}(const S&, const S&) = default; }}; using L = S<int>;'+U)
    a(f'd23_{k}_ct_samename',C+f'template <class T> struct S; bool operator{o}(const S<int>&, const S<int>&); {rt} operator{p}(const S<int>&, const S<int>&);\ntemplate <class T> struct S {{ T v; bool operator{o}(const S&) const = default; }}; using L = S<int>;\nbool g(const L& a, const L& b) {{ return a.operator{o}(b); }}\nint main() {{}}')
    a(f'd24_{k}_local_none',C+f'int main() {{ struct L {{ int v; {m} }}; L a{{1}}; return a {o} a; }}')
    a(f'd24_{k}_local_ambig',C+f'struct B {{ int v; }}; struct C2 {{ int w; }}; {rt} operator{p}(const B&, const B&); {rt} operator{p}(const C2&, const C2&);\nint main() {{ struct L : B, C2 {{ {m} }}; L a{{{{1}},{{2}}}}; return a {o} a; }}')
# primary comparisons hit by the same write
MM='struct M { int v; };\n'
for nm_,first_ in (('1',True),('2',False)):
    ord_=lambda x,y: (x+'\n'+y) if first_ else (y+'\n'+x)
    a(f'p01_eq_out_order{nm_}',MM+'struct L;\n'+ord_('bool operator==(const M&, M);','bool operator==(const L&, const L&);')+'\nstruct L { M m; friend bool operator==(const L&, const L&); };\nbool operator==(const L&, const L&) = default;\nbool operator==(const M& a, M b) { return a.v == b.v; }\nint main() { L a{{1}}, b{{1}}; return a == b ? 7 : 50; }')
    a(f'p02_ss_out_order{nm_}',C+MM+'struct L;\n'+ord_('std::strong_ordering operator<=>(const M&, M);','std::strong_ordering operator<=>(const L&, const L&);')+'\nstruct L { M m; friend std::strong_ordering operator<=>(const L&, const L&); };\nstd::strong_ordering operator<=>(const L&, const L&) = default;\nstd::strong_ordering operator<=>(const M& a, M b) { return a.v <=> b.v; }\nint main() { L a{{1}}, b{{2}}; return a < b ? 7 : 50; }')
a('p03_eq_in',MM+'bool operator==(const M& a, M b) { return a.v == b.v; }\nstruct L { M m; friend bool operator==(const L&, const L&) = default; };\nint main() { L a{{1}}, b{{1}}; return a == b ? 7 : 50; }')
# the same write without a defaulted comparison: x86 function multiversioning
F='__attribute__((target("default")))'; V='__attribute__((target("avx2")))'
a('v01_mv_ne_eq',f'struct M {{ int v; }}; struct E {{ E(int); int v; }};\nbool operator==(const M& a, const M& b) {{ return a.v == b.v; }}\n{F} bool operator!=(const M& a, E b) {{ return a.v != b.v; }}\n{V} bool operator!=(const M& a, E b) {{ return a.v != b.v; }}\nint main() {{ M a{{1}}, b{{1}}; return a != b ? 50 : 7; }}')
a('v02_mv_eq_rev',f'struct M {{ int v; }};\n{F} bool operator==(const M& a, int b) {{ return a.v == b; }}\n{V} bool operator==(const M& a, int b) {{ return a.v == b; }}\nint main() {{ M a{{1}}; return (1 == a) && (a == 1) ? 7 : 50; }}')
a('v03_mv_member_eq_rev',f'struct M {{ int v;\n{F} bool operator==(int b) const {{ return v == b; }}\n{V} bool operator==(int b) const {{ return v == b; }} }};\nint main() {{ M a{{1}}; return (1 == a) && (a == 1) ? 7 : 50; }}')
a('v04_mv_ss_rev',C+f'struct M {{ int v; }};\n{F} std::strong_ordering operator<=>(const M& a, int b) {{ return a.v <=> b; }}\n{V} std::strong_ordering operator<=>(const M& a, int b) {{ return a.v <=> b; }}\nint main() {{ M a{{1}}; return (0 < a) && (a < 2) ? 7 : 50; }}')
a('v05_mv_plus_eq',f'struct M {{ int v; }};\nbool operator==(const M& a, const M& b) {{ return a.v == b.v; }}\n{F} bool operator!=(const M& a, const M& b) {{ return a.v != b.v; }}\n{V} bool operator!=(const M& a, const M& b) {{ return a.v != b.v; }}\nint main() {{ M a{{1}}, b{{1}}; return a != b ? 50 : 7; }}')
# drafts of the spurious-warning case
a('w01_friend_ne_member_eq','struct L { int v; bool operator==(const L& o) const { return v == o.v; }\n  friend bool operator!=(const L&, const L&) = default; };\nint main() { return 0; }')
a('w02_friend_ne_fwd_eq','struct L; bool operator==(const L&, const L&);\nstruct L { int v; friend bool operator!=(const L&, const L&) = default; };\nint main() { return 0; }')
a('w03_friend_ne_defaulted_member_eq','struct L { int v; bool operator==(const L&) const = default;\n  friend bool operator!=(const L&, const L&) = default; };\nint main() { return 0; }')
a('w04_friend_ne_hidden_eq','struct L { int v; friend bool operator==(const L&, const L&) = default;\n  friend bool operator!=(const L&, const L&) = default; };\nint main() { return 0; }')
a('w05_friend_lt_member_ss',C+'struct L { int v; auto operator<=>(const L&) const = default;\n  friend bool operator<(const L&, const L&) = default; };\nint main() { return 0; }')
a('w06_friend_ne_implicit_eq',C+'struct L { int v; auto operator<=>(const L&) const = default;\n  friend bool operator!=(const L&, const L&) = default; };\nint main() { return 0; }')
for n,s in D.items(): open(T+n+'.cpp','w').write(s)
open('$B/wp-5610-probes/rowsd.txt','w').write('\n'.join('D '+n for n in D)+'\n'); print(len(D))
