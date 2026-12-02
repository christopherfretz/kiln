// [temp.inst]/3, [basic.scope.block], [basic.link]/6 (WP-3927): block-scope
// function declarations inside template instantiations (ordinary functions,
// `extern` functions, overloaded operators, literal operators, hidden friends,
// class-template members, generic lambdas, differing parameter names, and
// block-scope `extern` variables) chain onto their namespace-scope entity in
// either order and resolve to its definition.
//@ expect: run
//@ strict-diags
//@ exit: 0

struct A { int v; };
int g(int x) { return x + 1; }
int g(long x) { return (int)x + 2; }
bool operator==(A a, A b) { return a.v == b.v; }

template <class T> int t(T v) {
  int g(T y);
  bool operator==(A, A);
  struct L {
    friend bool operator==(A, A);
    static int call(T x) { return g(x); }
  };
  A a{1}, b{1};
  return g(v) + L::call(v) + (a == b);
}

// Namespace-scope definition AFTER explicit instantiation (ordinary fn + operator + literal op).
struct B { int v; };
template <class T> int f_after(T x) {
  extern T h_after(T param_a);
  return h_after(x);
}
template int f_after<int>(int);
int h_after(int param_b) { return param_b + 3; }

template <class T> bool op_after(T a, T b) {
  bool operator==(T, T);
  return a == b;
}
template bool op_after<B>(B, B);
bool operator==(B a, B b) { return a.v == b.v; }

struct C { int v; };
bool operator==(C a, C b) { return a.v == b.v; }
template <class T> bool op_before(T a, T b) {
  bool operator==(T, T);
  return a == b;
}
template bool op_before<C>(C, C);

int operator""_k(unsigned long long x) { return (int)x + 10; }
template <class T> T lit_before() {
  T operator""_k(unsigned long long);
  return operator""_k(5);
}
template int lit_before<int>();

template <class T> T lit_after() {
  T operator""_m(unsigned long long);
  return operator""_m(6);
}
template int lit_after<int>();
int operator""_m(unsigned long long x) { return (int)x + 20; }

// Hidden friend matched by block-scope declaration in template instantiation.
struct H { int v; friend int hf(H); };
template <class T> int call_hf(T x) {
  int hf(T);
  return hf(x);
}
template int call_hf<H>(H);
int hf(H h) { return h.v + 4; }

// Class template member function + generic lambda + block-scope extern var.
int mem_fn(int a) { return a + 7; }
template <class T> struct Box {
  int run(T x) { extern int mem_fn(T b); return mem_fn(x); }
};
template struct Box<int>;

int lam_fn(int a) { return a + 8; }
int use_glam(int v) {
  auto L = [](auto x) { extern int lam_fn(decltype(x) b); return lam_fn(x); };
  return L(v);
}

int gv = 42;
template <class T> T read_gv() { extern T gv; return gv; }
template int read_gv<int>();

int main() {
  int r = t(1) + t(1L)                   // (2+2+1) + (3+3+1) = 12
        + f_after(10)                    // 13
        + (op_after(B{3}, B{3}) ? 1 : 0) // 1
        + (op_before(C{4}, C{4}) ? 1 : 0) // 1
        + lit_before<int>()              // 15
        + lit_after<int>()               // 26
        + call_hf(H{5})                  // 9
        + Box<int>{}.run(2)              // 9
        + use_glam(3)                    // 11
        + read_gv<int>();                // 42
  return r == (12 + 13 + 1 + 1 + 15 + 26 + 9 + 9 + 11 + 42) ? 0 : 1;
}
