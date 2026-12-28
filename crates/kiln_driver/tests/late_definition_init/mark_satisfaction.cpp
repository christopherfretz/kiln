// The answer of a satisfaction check is kept. `by_variable` and `by_function` read an answer that `other` asked for
// first, at the end of the unit; `adl` is declared after the uses, so clang takes 5 where g++ 14 takes 6. The one
// of `M` is declared before them: no mark.
template <class T> concept Has = requires(T t) { adl(t); };
template <class T> concept Both = Has<T> && sizeof(T) == 1;
template <class T> int by_variable = Has<T> ? 5 : 6;
template <class T> constexpr int chosen() { return 6; }
template <class T> constexpr int chosen() requires Both<T> { return 5; }
template <class T> int by_function = chosen<T>();
template <class T> int other() { return Has<T> + Both<T>; }
namespace N { struct A {}; }
namespace M { struct B {}; void adl(B); }
int first() { return other<N::A>() + other<M::B>(); }
int before() { return by_variable<N::A> + by_function<N::A>; }
int unmarked() { return by_variable<M::B> + by_function<M::B>; }
namespace N { void adl(A); }
int main() { return first() * 0 + before() + unmarked(); }
