// The included prefix of prefixed.cpp (WP-5452 digest input).
namespace p {
template <class T> struct Traits { using value_type = typename T::value_type; };
template <class T> using value_t = typename Traits<T>::value_type;
template <class T> struct Vec { using value_type = T; T data[2]; };
}
