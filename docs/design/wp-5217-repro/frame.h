#ifdef ALT
#define K(x) x
#define D(x)
#define SEL(a, b) a b
#else
#define K(x)
#define D(x) x
#define SEL(a, b) a
#endif
#define ID(x) x
#define APPLY(m, x) m(x)
#define CALL(m, args) m args
#define OPENQ namespace q { K( } )
#define OBJ (namespace q {, })
#define TWO namespace q {, }
#define NS(...) namespace q { __VA_ARGS__ }
