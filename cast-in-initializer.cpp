// A lost certificate, not a false one: the initializer of `de` has a cast, which is not on the closed list.
// `alias:A<int>` reads `cert=1` on main and `cert=0` with WP-5645; with `= -1` it is certified on both.
constexpr unsigned long de = static_cast<unsigned long>(-1);
template<class T> concept C = sizeof(T) != de;
template<class T> using A = int[C<T> ? 2 : 1];
A<int> x;
static_assert(sizeof(x) == 2 * sizeof(int));
