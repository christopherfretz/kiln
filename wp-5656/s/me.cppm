module;
namespace std { class type_info { public: virtual ~type_info(); }; }
struct P { virtual ~P() {} }; P mko(int);
template<int I> P vo = mko(I);
template<int I> struct A { static P o; };
template<int I> P A<I>::o = mko(I);
export module md;
#ifdef TU
#define export
#endif
export template<class T> const std::type_info *t1() { return &typeid(vo<1>); }
export template<class T> const std::type_info *t2() { return &typeid(*&A<2>::o); }
export inline const std::type_info *t3(const std::type_info &x = typeid(vo<3>)) { return &x; }
export template<class T> int t4() { return sizeof(vo<4>); }
