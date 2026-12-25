template <class T> concept Z = requires { sizeof(T[0]); };
template <class T> struct Ar { int *operator->(); };
template <Z T> struct Ar<T> { struct N { int nope; }; N *operator->(); };
int hit(...);
template <class X, class T> concept C = requires(X x, T t) { t->nope; hit(x); };
struct E {};
bool x = C<E, Ar<E>>;
