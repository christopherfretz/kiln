struct B { using t = int; };
template <class U> using Alias = B;
template <class...> struct L { static constexpr int n = 0; };
template <class A, class... R> struct L<A, R...> { static constexpr int n = 1 + L<R...>::n; };
template <class... Ts> int k() { return L<typename Alias<Ts>::t...>::n; }
int main() { return k<int, long>() == 2 ? 0 : 1; }
