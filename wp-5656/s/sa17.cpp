namespace std { class type_info { public: virtual ~type_info(); }; }
struct S { virtual ~S(); int m; }; S gs;
static_assert(((void)typeid(gs), 1), "");
extern S es; static_assert(((void)typeid(es), 1), "");
template<class T> S vo = S(); static_assert(((void)typeid(vo<int>), 1), "");
