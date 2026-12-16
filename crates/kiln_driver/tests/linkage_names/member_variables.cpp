int make();
struct SM { template<class T> static int n; };
template<class T> int SM::n = 4;
int use() { return SM::n<int>; }
struct Decl { template<class T> static int n; };
int read_decl() { return Decl::n<int>; }
struct Dynamic { template<class T> static int n; };
template<class T> int Dynamic::n = make();
int read_dyn() { return Dynamic::n<int>; }
struct Zero { template<class T> static int n; };
template<class T> int Zero::n;
int read_zero() { return Zero::n<int>; }
struct Late { template<class T> static int n; };
int read_late() { return Late::n<int>; }
template<class T> int Late::n = 7;
template<> int SM::n<float>;
extern template int SM::n<char>;
template int SM::n<long>;
template<> int SM::n<short> = 9;
int others() { return SM::n<float> + SM::n<char> + SM::n<long> + SM::n<short>; }
struct Const { template<class T> static const int n = 5; };
int const *p = &Const::n<int>;
struct Partial { template<class T> static int n; };
template<class T> int Partial::n<T*>;
int read_partial() { return Partial::n<int*>; }
template<class U> struct CT { template<class T> static int m; };
template<class U> template<class T> int CT<U>::m<T*>;
int r_ct() { return CT<int>::m<long*>; }
template<class U> struct CD { template<class T> static int m; template<class T> static int m<T*>; };
template<class U> template<class T> int CD<U>::m<T*>;
int r_cd() { return CD<int>::m<long*>; }
struct Selected { template<class T> static int n; };
template<class T> int Selected::n<T*> = 8;
int read_selected() { return Selected::n<int*>; }
struct UE { template<class T> static int n; };
template<class T> int UE::n = make();
unsigned long r_ue = sizeof(UE::n<int>);
struct UZ { template<class T> static int n; };
template<class T> int UZ::n = 5;
decltype(UZ::n<int>) r_uz = 1;
