// Inherited, defaulted and implicit members.
int sink(int);
struct N { N(); N(const N&); ~N(); N& operator=(const N&); };
struct B { B(int, int = 3) { sink(1); } B(const char*, ...) { sink(1); }
    template <class... T> B(T*...) { sink(1); } explicit B(long) noexcept { sink(1); }
protected: B(char) { sink(1); } };
struct V : virtual B { using B::B; V() : B(1) {} N n; };
struct W : V { using V::V; W() : B(1) {} N n; }; struct D : B { using B::B; N n; };
struct D2 : D { using D::D; N n; };
template <class T> struct TB { struct In { In(T) { sink(1); } }; TB(T, In) { sink(1); } };
template <class T> struct TD : TB<T> { using TB<T>::TB; N n; };
struct Din : TB<int>::In { using TB<int>::In::In; N n; };
namespace n { struct Bn { Bn(int) { sink(1); } }; }
namespace m { struct Dn : n::Bn { using n::Bn::Bn; N n; }; }
struct Cmp { int a; N n; bool operator==(const Cmp& o) const { return true; } };
struct Cm2 { Cmp c; bool operator==(const Cm2&) const = default; };
struct Vd { virtual ~Vd() = default; virtual int f() { return 1; } N n; };
struct Vd2 : Vd { int f() override { return 2; } }; struct Vv : virtual Vd { N k; };
struct Un { union { N n; int i; }; Un() : i(1) {} ~Un() {} }; struct Ar { N n[3]; };
struct Rf { N& r; N n; }; struct Mv { N n; Mv(Mv&&) = default; Mv() = default; };
struct Ex { N n; explicit operator bool() const { return true; } Ex() = default;
    Ex(const Ex&) = default; };
template <class T> struct Dt { Dt() = default; ~Dt() = default; Dt(const Dt&) = default; T t; };
template struct Dt<N>; extern template struct Dt<Ar>;
int use() { W w(1); V v(1); int i; D d(1), d3(1L); D2 e(1), e2(1L); TD<int> t(1, TB<int>::In(1));
    Din di(1); m::Dn dn(1); Cm2 c, c2(c); c2 = c; c == c2; Vd2 vv, vv2(vv); vv2 = vv; Vv q,
q2(q); q2 = q; delete new Vd2; delete new Vv; Un u; Ar a, a2(a); a2 = a; N nn; Rf r{nn}, r2(r);
Mv mv, mv2((Mv&&)mv); Dt<Ar> da, db(da); return 1; }
