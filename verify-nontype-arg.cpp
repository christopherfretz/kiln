template<class T> struct X {};
X<int *> x;
template<class T, X<T> *N> concept C = sizeof(N) == 8;
static_assert(C<int *, &x>);
