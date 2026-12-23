template<class T> constexpr double half(){return 0.5;}
decltype(float{half<int>()}) f=0.5f;
