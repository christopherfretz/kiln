namespace other { struct Os {}; template <class T> int first(Os, T &) { return 11; } }
namespace lib {
template <class...> using void_t = void;
struct no { static constexpr bool value = false; };
struct yes { static constexpr bool value = true; };
template <class, template <class...> class Op, class... A> struct detector { using value_t = no; };
template <template <class...> class Op, class... A> struct detector<void_t<Op<A...>>, Op, A...> { using value_t = yes; };
template <template <class...> class Op, class... A> using is_detected = typename detector<void, Op, A...>::value_t;
template <class T> T &ref();
template <class T> using has_first = decltype(first(other::Os(), ref<T>()));
template <class T> constexpr bool HasFirst = is_detected<has_first, T>::value;
template <class T> int pick(T &c) { if constexpr (HasFirst<T>) return first(other::Os(), c); else return 5; }
}
namespace acme { template <class T> int first(T *, T *); }
namespace legacy { struct K {}; }
int use() { legacy::K k; return lib::pick(k); }
