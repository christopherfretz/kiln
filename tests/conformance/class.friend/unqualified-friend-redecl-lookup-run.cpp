// Unqualified friend redeclarations of visible functions do not enter the
// enclosing namespace's lookup table (WP-3709, [class.friend]), yet every
// property that reads the redeclaration chain through lookup — inline friend
// definitions, constexpr evaluation, deduced auto return types, default
// arguments added after the friend, function template specializations and
// friend template definitions, subsequent namespace-scope redeclarations, and
// friends instantiated from class templates — must still work.
//@ expect: run
//@ args: -std=c++20
//@ stdout: 1 7 1 3 11 22 33 44

extern "C" int printf(const char *, ...);

// 1. Inline friend definition of a previously declared function.
int f();
struct S1 {
  friend int f() { return 1; }
};

// 2. Constexpr inline friend definition evaluated in a constant expression.
constexpr int g();
struct S2 {
  friend constexpr int g() { return 7; }
};
static_assert(g() == 7);

// 3. Deduced auto return type provided by a friend definition.
auto h();
struct S3 {
  friend auto h() { return 1; }
};
int x_h = h();

// 4. Default argument added on a namespace-scope redeclaration after the friend.
int k(int);
struct S4 {
  friend int k(int);
};
int k(int = 3);
int k(int v) { return v; }

// 5a. Explicit specialization of a function template after a friend names it.
template <class T> int t(T);
struct S5a {
  friend int t<>(int);
};
template <> int t(int v) { return v + 10; }

// 5b. Inline friend definition of a previously declared function template.
template <class T> int u(T);
struct S5b {
  template <class T> friend int u(T v) { return v + 21; }
};

// 7. Namespace-scope redeclaration and definition after a friend declaration.
int m();
struct S7 {
  friend int m();
};
int m();
int m() { return 33; }

// 8. Friend declaration in a class template instantiated before calling and defining.
int f2();
template <class T> struct ST {
  friend int f2();
};
ST<int> st_inst;
int call_f2() { return f2(); }
int f2() { return 44; }

int main() {
  printf("%d %d %d %d %d %d %d %d\n", f(), g(), x_h, k(), t(1), u(1), m(), call_f2());
}
