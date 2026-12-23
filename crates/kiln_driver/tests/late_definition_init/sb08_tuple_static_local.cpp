namespace std{ template<class T> struct tuple_size; template<unsigned long I,class T> struct tuple_element; }
constexpr int f(int);
struct T{ int v; template<unsigned long I> constexpr int get() const { return f(0); } };
template<> struct std::tuple_size<T>{ static constexpr unsigned long value=1; };
template<> struct std::tuple_element<0,T>{ using type=int; };
int g(){ static auto [x]=T{1}; return x; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
