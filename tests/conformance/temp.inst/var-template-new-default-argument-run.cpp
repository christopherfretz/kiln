//@ expect: run
//@ std: c++20
// WP-5674: [temp.inst]/12, [expr.new]/20: a `new` that depends on no template
// parameter uses the default arguments of its allocation function where the
// template around it is instantiated: a variable template specialization, a
// static data member or a function that only such an argument names is
// instantiated there. The program did not link.
using Size = decltype(sizeof(0));
struct C { int id; C(int n) : id(n) {} };
template<int N> C v = C(N);
template<int N> struct M { static C m; };
template<int N> C M<N>::m = C(N);
template<int N> int function() { return N; }
int seen[40];
#define CLASS(NAME, N, USE) \
  struct NAME { \
    int x = 0; \
    NAME() {} \
    NAME(int n) : x(n) {} \
    static void *operator new(Size n, int k = USE(N)) { seen[k] += N; return ::operator new(n); } \
    static void *operator new(Size n, char, int k = USE(N + 1)) { seen[k] += N + 1; return ::operator new(n); } \
    static void *operator new[](Size n, int k = USE(N + 2)) { seen[k] += N + 2; return ::operator new(n); } \
  };
#define VARIABLE(N) v<N>.id
#define MEMBER(N) M<N>::m.id
#define FUNCTION(N) function<N>()
CLASS(Variable, 1, VARIABLE)
CLASS(Member, 4, MEMBER)
CLASS(Function, 7, FUNCTION)
template<class T> int plain() { delete new Variable; delete new Member; delete new Function; return 0; }
template<class T> int placement() { delete new ('a') Variable; delete new ('a') Member; delete new ('a') Function; return 0; }
template<class T> int array() { delete[] new Variable[2]; delete[] new Member[2]; delete[] new Function[2]; return 0; }
// Each form has a class of its own: one use is enough for a definition.
CLASS(Empty, 10, VARIABLE)
CLASS(Value, 13, VARIABLE)
CLASS(Braces, 16, VARIABLE)
CLASS(InMember, 19, VARIABLE)
CLASS(InLambda, 22, VARIABLE)
CLASS(InArgument, 25, VARIABLE)
CLASS(InInitializer, 28, VARIABLE)
template<class T> int empty() { delete new Empty(); return 0; }
template<class T> int value() { Value *p = new Value(5); int r = p->x - 5; delete p; return r; }
template<class T> int braces() { Braces *p = new Braces{5}; int r = p->x - 5; delete p; return r; }
template<class T> struct K {
  InInitializer *p = new InInitializer;
  ~K() { delete p; }
  int member() { delete new InMember; return 0; }
};
template<class T> int lambda() { return [] { delete new InLambda; return 0; }(); }
int drop(InArgument *p) { delete p; return 0; }
template<class T> int argument() { return drop(new InArgument); }
struct Reference {
  int x = 0;
  static void *operator new(Size n, const C &k = v<31>) { seen[k.id] += 31; return ::operator new(n); }
};
template<class T> int reference() { delete new Reference; return 0; }
int main() {
  if (plain<int>() || placement<int>() || array<int>() || empty<int>() || value<int>() || braces<int>()) return 50;
  if (K<int>().member() || lambda<int>() || argument<int>() || reference<int>()) return 51;
  for (int i = 1; i < 10; ++i) if (seen[i] != i) return i;
  for (int i = 10; i < 32; i += 3) if (seen[i] != i) return i;
  return 0;
}
