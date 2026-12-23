int h();
template<class T> int t(){ const int v=h(); const int w=7; return v+w; }
int main(){ return t<int>()+t<long>()+t<char>(); }
