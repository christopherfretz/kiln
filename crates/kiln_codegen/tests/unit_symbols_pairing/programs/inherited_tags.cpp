// Abi tags of inherited constructors.
#define TAG(x) __attribute__((abi_tag(x)))
int sink(int);
struct B { TAG("c") B(int) { sink(1); } TAG("m") B(int, char) { sink(1); }
    template <class T> TAG("mt") B(T*) { sink(1); } B(long, long) { sink(1); }
    template <class T> B(T*, long) { sink(1); } };
struct D : B { using B::B; int d = sink(1); };
struct E : D { using D::D; int e = sink(1); };
template <class T> struct TB { TAG("c") TB(T) { sink(1); } TB(T, int) { sink(1); }
    template <class U> TAG("u") TB(T, U*) { sink(1); } };
template <class T> struct TD : TB<T> { using TB<T>::TB; int d = sink(1); };
struct FromT : TB<int> { using TB<int>::TB; int d = sink(1); };
struct TAG("cl") TaggedB { TaggedB(int) { sink(1); } };
struct FromTagged : TaggedB { using TaggedB::TaggedB; int d = sink(1); };
struct TAG("cl") TaggedD : B { using B::B; int d = sink(1); };
void use() { int i; D a(1), b(1, 'c'), c(&i), d(1L, 1L), x(&i, 1L); E e(1), e2(1L, 1L);
    TD<int> t(1), u(1, 1), v(1, &i); TD<char> tc('c'); FromT f(1), g(1, 1), h(1, &i);
FromTagged ft(1); TaggedD td(1), tdd(1L, 1L); }
