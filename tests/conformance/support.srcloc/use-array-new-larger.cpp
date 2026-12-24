// [expr.new]/9, [temp.inst]/4 (WP-6073): the bound of an array
// new-expression leaves no element out where the initializer is written, but
// a use does: the default constructor, whose body is ill-formed, is
// instantiated for it, also for a use in a variable template.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 14:59 error "static assertion failed due to requirement 'sizeof(int) < 0'"
//@ diag: 14:59 error "static assertion failed due to requirement 'sizeof(int) < 1'"
//@ diag: 14:59 error "static assertion failed due to requirement 'sizeof(int) < 2'"
constexpr int line(int l = __builtin_LINE()) { return l; }
template <int N> struct Never {
  int v;
  Never(int x) : v(x) {}
  template <class T = int> Never() : v(5) { static_assert(sizeof(T) < N); }
};
struct Member { Never<0> *p = new Never<0>[line() < 50 ? 2 : 3]{1, 2}; };
int argument(Never<1> *p = new Never<1>[line() < 50 ? 2 : 3]{1, 2}) { return p[1].v; }
struct InTemplate { Never<2> *p = new Never<2>[line() < 50 ? 2 : 3]{1, 2}; };
struct Unused { Never<3> *p = new Never<3>[line() < 50 ? 2 : 3]{1, 2}; };
#line 100
Member member{};
int i = argument();
template <class T> int variable = InTemplate{}.p[1].v;
