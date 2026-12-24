// Each `g_*` is emitted at the end of the unit, where its class object has a value: clang folds it there, whatever
// was defined late, and the object needs no guard. `with_destructor` keeps one for its exit registration.
struct P { int n; };
struct H { int n; constexpr H(int x) : n(x) {} };
struct Late { int n; constexpr Late(int); };
struct Destroyed { int n; constexpr Destroyed(int x) : n(x) {} ~Destroyed() {} };
struct Member { constexpr int m() const; };
struct Later;
constexpr int f();
constexpr int size(Later *);
extern const int k;
extern const H object;
constexpr int value(const H &h) { return h.n; }

inline P *g_function() { static P p = P{f()}; return &p; }
inline H *g_constant() { static H p = H(k); return &p; }
inline H *g_object() { static H p(value(object)); return &p; }
template <class T> auto *g_class() { static H p(size((T *)0)); return &p; }
H *before_later = g_class<Later>();
inline H *g_member() { static H p = H(Member().m()); return &p; }
inline Late *g_constructor() { static Late p(10); return &p; }
inline H *g_thread() { static thread_local H p(f()); return &p; }
inline Destroyed *with_destructor() { static Destroyed p(f()); return &p; }
namespace N {
constexpr int inside();
H at_block_end(inside());
H too_late(f());
constexpr int inside() { return 10; }
}

struct Later { int n; };
constexpr int size(Later *) { return sizeof(Later) + 6; }
constexpr int f() { return 10; }
const int k = 10;
constexpr H object(10);
constexpr int Member::m() const { return 10; }
constexpr Late::Late(int x) : n(x) {}
int main() {
  int sum = g_function()->n + g_constant()->n + g_object()->n + before_later->n + g_member()->n +
            g_constructor()->n + g_thread()->n + with_destructor()->n + N::at_block_end.n + N::too_late.n;
  return sum == 100 ? 0 : 1;
}
