// Not marked, although g++ gives 1: `other` asks for `Has<S>` once `g` is declared, and the answer is kept. Without
// `other`, argument-dependent lookup finds `g` for `v<S>` itself, which is marked then.
struct S {};
template <class T, class = void> struct Has { static constexpr int value = 1; };
template <class T> struct Has<T, decltype(void(g(T())))> { static constexpr int value = 2; };
template <class T> int v = Has<T>::value;
int first() { return v<S>; }
void g(S);
constexpr int other = Has<S>::value;
int main() { return first() + other * 0; }
