template<class T> constexpr int five(){ return 5; }
struct R { const char &r; };
decltype(R{five<int>()}) r{'x'};
