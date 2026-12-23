template<class T> constexpr int five(){return 5;}
int n=sizeof(char{five<int>()});
