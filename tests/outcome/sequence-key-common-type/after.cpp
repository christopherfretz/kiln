template<class...> struct Base;
template<class T> struct Has { using type = T; };
struct Empty {};
template<class... Ts> __builtin_common_type<Base, Has, Empty, Ts...> pick(Ts...) { return {}; }
int main() { (void)pick(1, 2); }
