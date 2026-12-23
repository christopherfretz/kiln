template<class T> constexpr int five(){ return 5; }
using V = char __attribute__((ext_vector_type(2)));
decltype(V{five<int>(), 1}) v;
