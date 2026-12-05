export module failed_head;
export {
struct Token { using Type = long *; };
template<class T, typename T::Type N = 1> struct CP {};
template<class T> concept KC = (sizeof(CP<T>) > 0);
template<KC T> char select(T);
long select(...);
inline constexpr int result = sizeof(select(Token{}));
}
