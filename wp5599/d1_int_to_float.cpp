template<class T> constexpr int five(){return 5;}
decltype(float{five<int>()}) f=5.0f;
