#ifdef ALT
#define END ; extern "C"
#else
#define END ;
#endif
void keep1() END
namespace legacy {
void a();
void other();
}
void user() { legacy::a(); legacy::other(); }
