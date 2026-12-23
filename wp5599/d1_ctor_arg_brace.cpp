template<class T> constexpr int five(){return 5;}
struct W { constexpr W(char){} };
decltype(W{five<int>()}) w('x');
