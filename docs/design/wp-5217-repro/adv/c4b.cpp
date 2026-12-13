#ifdef ALT
#define END ; extern "C"
#else
#define END ;
#endif
namespace legacy {
void keep1() END
void other();
void a();
}
void user() { legacy::a(); legacy::other(); }
