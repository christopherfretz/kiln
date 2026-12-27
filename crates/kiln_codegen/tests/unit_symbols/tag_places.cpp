// Abi tags beside the other forms of a name.
int sink(int);
namespace std { inline namespace __attribute__((abi_tag("cxx11"))) v {
    template <class C> struct basic { C* p; basic() { sink(1); } basic(const C*) { sink(1); }
        ~basic() { sink(1); } basic(const basic&) { sink(1); }
        basic& operator=(const basic&) { return *this; } int size() const { return 1; } static int count;
        template <class U> basic& append(U, U) { return *this; } };
    template <class C> int basic<C>::count = sink(1);
    typedef basic<char> string;
} }
using std::string;
struct __attribute__((abi_tag("t"))) T { int v; };
template <class A> struct Vec { A* a; void push(A&&) {} void push(const A&) {} A* data() { return a; }
    template <class... X> A& emplace(X&&...) { return *a; } using value = A; Vec(int) {} ~Vec() {} };
template <class A, class B> struct Pair { A a; B b; template <class U, class V> Pair(U&&, V&&) {} };
enum K { k0 };
int by_value(string, T) { return 1; }
int by_reference(const string&, string&&, T&) { return 1; }
int with_function(int (*)(string), T (*)(int)) { return 1; }
int with_array(const string (&)[3], T (*)[2]) { return 1; }
int with_member(int string::*, int (T::*)(string) const) { return 1; }
int with_enum(string*, K) { return 1; }
string result(K) { return string(); }
template <class A> int parameter(A, string) { return 1; }
template <class A> int specialization(Vec<A>&, string) { return 1; }
template <class A> typename Vec<A>::value dependent(Vec<A>&, string) { return A(); }
template <class... A> int pack(string, A&&...) { return 1; }
template <int N> int value(string) { return N; }
struct C {
    string name() const { return string(); } bool operator==(const string&) const { return 1; }
    operator string() const { return string(); } explicit C(string) {} static string made(string) {
        return string(); } string field; static string shared;
};
string C::shared;
inline string counted(int) { static int n = sink(1); return string("a"); }
inline int around(string) {
    static int s = sink(2); struct L { int g(int) { return 1; } }; auto f = [](int x) { return x; };
    return s + L().g(1) + f(1);
}
static int own(string) { return 1; }
namespace { int hidden(string) { return 1; } struct H { int g(string) { return 1; } }; }
string global;
// Rarer forms.
struct Rq { string& l() & { sink(1); return global; } string&& m() && { return static_cast<string&&>(global); }
    const string& c() const& { return global; } static string* p; string f; int v(string, ...) const { return 1; } };
string* Rq::p;
template <class A> struct Rt { A& l() & { return *p; } const A& c() const& { return *p; } A* p; };
int restricted(string* __restrict*, T* __restrict&) { return 1; }
template <class A> int restricted_parameter(A* __restrict, string* __restrict) { return 1; }
template <class A> using Same = A;
template <class A> using Vecs = Vec<A>;
template <class A> int aliased(Same<A>*, Vecs<A>&, string) { return 1; }
template <class A> Vecs<A>* alias_result(Vec<A>&, T) { return nullptr; }
int variadic(const string&, ...) { return 1; }
int nothrow(void (*)(string) noexcept, T (*)(int) noexcept) { return 1; }
int ref_function(int (string::*)() const&, int (T::*)(string) &&) { return 1; }
string some_string; T some_t;
template <string* P> int address() { return 1; }
template <class A, A* P> struct Ad { int g() { return 1; } };
template <int T::* P> int member() { return 1; }
template <bool (*F)(const string&)> int function() { return 1; }
bool predicate(const string&) { return 1; }
template <int N> int sized(int (&)[N], string) { return N; }
template <double D> int floating(T) { return 1; }
typedef struct { int v; } Named;
int typedef_named(Named, string) { return 1; }
enum { un0 };
template <class A> int unnamed(A, string) { return 1; }
extern "C++" { int linked(string) { return 1; } }
namespace n { string scoped; T* pointer; }
int use() {
    string s; T t{}; Vec<string> v(1); v.push(s); v.push(string()); v.data(); v.emplace("a", 1);
    Vec<T> w(1); w.push(t); w.push(T()); w.data(); w.emplace(); global = s; Pair<string, int> p("a", 1); Pair<T, string> q(t, s);
    s.append(1, 2); s.append(t, t); parameter(1, s); parameter(s, s); specialization(v, s);
    dependent(v, s); pack(s, 1, 'c'); pack(s, s, t); pack(s); value<3>(s); C c(s); c.name(); c == s;
    (string) c; C::made(s); counted(1); around(s); own(s); hidden(s); H().g(s); s.size();
    Rq q1; q1.l(); Rq().m(); q1.c(); q1.v(s, 1); Rt<string> rt; rt.l(); rt.c(); Rt<T> ru; ru.l();
    restricted_parameter(&t, &s); restricted_parameter(&s, &s); aliased((int*)0, *(Vec<int>*)0, s);
    aliased(&s, v, s); alias_result(v, t); alias_result(w, t); address<&some_string>();
    address<nullptr>(); Ad<string, &some_string>().g(); Ad<T, &some_t>().g(); Ad<T, nullptr>().g();
    member<&T::v>(); function<predicate>(); int three[3]; sized(three, s); floating<1.5>(t);
    unnamed(un0, s);
    return std::string::count;
}
// idle _ZN12_GLOBAL__N_11H{C1,C2}Ev _ZN1C{C1,C2,C5}EOS_ _ZN1C{C1,C2,C5}ERKS_ _ZN1CaSEOS_
// idle _ZN1CaSERKS_ _ZN1TB1t{C1,C2,C5}EOS_ _ZN1TB1t{C1,C2,C5}ERKS_ _ZN1TB1t{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN1TB1taSEOS_ _ZN1TB1taSERKS_ _ZN2Rq{C1,C2,C5}EOS_ _ZN2Rq{C1,C2,C5}ERKS_ _ZN2RqaSEOS_
// idle _ZN2RqaSERKS_ _ZN2RtI1TB1tE{C1,C2,C5,D1,D2,D5}Ev
// idle _ZN2RtINSt1v5basicIcEEE{C1,C2,C5,D1,D2,D5}Ev _ZN3VecI1TB1tE{C1,C2,C5}ERKS1_
// idle _ZN3VecINSt1v5basicIcEEE{C1,C2,C5}ERKS3_ _ZN3VecIiE{C1,C2,C5}Ei _ZN3VecIiE{D1,D2,D5}Ev
// idle _ZN3VecIiE4dataEv _ZN3VecIiE4pushEOi _ZN3VecIiE4pushERKi
// idle _ZN4PairI1TB1tNSt1v5basicIcEEE{C1,C2,C5}EOS4_
// idle _ZN4PairI1TB1tNSt1v5basicIcEEE{C1,C2,C5}ERKS4_ _ZN4PairI1TB1tNSt1v5basicIcEEEaSEOS4_
// idle _ZN4PairI1TB1tNSt1v5basicIcEEEaSERKS4_ _ZN4PairINSt1v5basicIcEEiE{C1,C2,C5}EOS3_
// idle _ZN4PairINSt1v5basicIcEEiE{C1,C2,C5}ERKS3_ _ZN4PairINSt1v5basicIcEEiEaSEOS3_
// idle _ZN4PairINSt1v5basicIcEEiEaSERKS3_ _ZNKR2RtI1TB1tE1cEv
// idle _ZZ6aroundNSt1v5basicIcEEEN1L{C1,C2,C5}Ev _ZZ6aroundNSt1v5basicIcEEENUliE_{D1,D2,D5}Ev
// left _Z6memberIXadL_ZN1TB1t1vEEEEiv
// left _Z7addressILPNSt1v5basicIcEE0EEiv
// left _Z7addressIXadL_Z11some_stringB5cxx11EEEiv
// left _Z7unnamedI8._anon_2EiT_NSt1v5basicIcEE
// left _Z8functionIXadL_Z9predicateRKNSt1v5basicIcEEEEEiv
// left _ZN2AdI1TB1tLPS0_0EE1gEv
// left _ZN2AdI1TB1tXadL_Z6some_tB1tEEE1gEv
// left _ZN2AdINSt1v5basicIcEEXadL_Z11some_stringB5cxx11EEE1gEv
