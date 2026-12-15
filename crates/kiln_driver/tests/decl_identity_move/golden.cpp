namespace n {
int f(int);
struct S { int member(double); };
template<class T, unsigned N> struct SmallVector {};
template<class T, unsigned N, class Range> SmallVector<T, N> to_vector_of(Range&&);
template<class T, unsigned N> struct Traits {};
template<unsigned N> struct Traits<int, N> {};
template<> struct Traits<long, 2> {};
template<int N> using Number = Traits<int, N>;
template<class T> auto by_ref(T t) -> decltype(t);
}
