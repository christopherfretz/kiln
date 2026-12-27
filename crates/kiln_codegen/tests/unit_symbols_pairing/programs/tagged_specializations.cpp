// A tag beside an explicit specialization, or on a member of one.
#define TAG(...) __attribute__((abi_tag(__VA_ARGS__)))
int sink(int);
template <class T> TAG("v") int v = sink(1);
template <> int v<int> = sink(2);
template <> TAG("w") int v<long> = sink(3);
template <class T> int v<T*> = sink(4);
template <class T> struct C {
    TAG("m") int in() { return 1; }
    TAG("m") int out();
    TAG("m") static int s;
    TAG("m") static inline int i = sink(5);
    template <class U> TAG("m") int t(U) { return 1; }
};
template <class T> int C<T>::out() { return 1; }
template <class T> int C<T>::s = sink(6);
template <> int C<char>::in() { return 2; }
template <> int C<char>::s = sink(7);
template <> struct C<int> {
    TAG("m") int in() { return 1; }
    TAG("m") int out();
    TAG("m") static int s;
};
int C<int>::out() { return 1; }
int C<int>::s = sink(8);
template <class T> TAG("f") int f(T) { return 1; }
template <> int f(char) { return 2; }
const void* use(int n) {
    C<long> l; l.in(); l.out(); l.t(1); C<char> c; c.in(); C<int> i; i.in(); i.out(); f(1); f('a');
    const void* a[] = {&v<char>, &v<int>, &v<long>, &v<int*>, &C<long>::s, &C<long>::i, &C<int>::s};
    return a[n];
}
