struct A { virtual ~A(); virtual int f(); virtual int p() = 0; virtual int d() = delete; };
struct B : A { int f(); int p() override { return 1; } int d() = delete; };
struct C : B {};
template <class T> struct D : B { int f(); virtual T g() { return T(); } };
D<int> *u(D<int> *x) { return x; }
struct E : D<int> { };
struct M { virtual M &operator=(const M &); virtual ~M() = default; };
struct N : M { };
void z(N &a, N &b) { struct L : A { int f() { return 2; } int p() { return 3; } }; }
auto lam = [](auto x) { struct Q { virtual int q() { return 1; } }; return 1; };
int lamc = lam(1);
