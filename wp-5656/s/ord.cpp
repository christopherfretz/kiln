struct P { virtual ~P(); int m; }; P &mk(int); void use(P &); 
template<class T> P &vr = mk(2); template<class T> P vo;
template<class T> void h() { use(vr<unsigned>); use(vo<unsigned>); }
template void h<int>(); template void h<long>();
