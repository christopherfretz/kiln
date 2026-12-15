// Linkage-name parity corpus. Exercise discardable definitions so the
// object has an observable symbol for each of their ABI entry points.
namespace legacy {
struct FPClassTest { int n; };
bool fneg(FPClassTest);
}
bool use(legacy::FPClassTest x) { return legacy::fneg(x); }
namespace {
int nope() { return 1; }
}
extern "C" int exported(int a) { return a; }
int factory();

template<class T> T square(T x) { return x * x; }
extern template int square<int>(int);
template long square<long>(long);

struct Base {
  Base();
  virtual ~Base();
  virtual int f();
  static int value;
};
Base::Base() {}
Base::~Base() {}
int Base::f() { return 2; }
int Base::value = 3;

struct D : virtual Base {
  D();
  ~D();
  int f() override;
};
D::D() {}
D::~D() {}
int D::f() { return 3; }

inline int variable = factory();
inline int fixed = 42;
thread_local int tls = factory();
thread_local int fixed_tls = 42;
extern thread_local int foreign_tls;
inline int &local() {
  static int x = factory();
  return x;
}
inline __attribute__((gnu_inline)) int header(int y) { return y; }
[[gnu::abi_tag("v1")]] int version(int x) { return x; }
int client(int i) {
  D d;
  return local() + variable + fixed + tls + foreign_tls + fixed_tls
       + square(i) + square(2L) + square(1.0) + d.f() + header(i);
}

template<class T> inline T token = T{11};
template<> int token<int> = 7;
template long token<long>;
extern template short token<short>;
int vars() {
  return token<int> + token<long> + token<short> + token<unsigned>;
}

// A construction table for Left inside Both, in addition to their VTTs.
struct Left : virtual Base { ~Left() override; };
Left::~Left() {}
struct Both : Left { ~Both() override; };
Both::~Both() {}
int make() { Both b; return b.f(); }

// Descriptor demands without virtual dispatch.
struct Plain { int value; };
void toss() { throw Plain{42}; }
void toss_pointer(const Plain **p) { throw p; }
enum class Code { first, second };
void toss_code(Code c) { throw c; }
