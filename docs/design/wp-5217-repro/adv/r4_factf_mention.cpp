#define F(a, b) a
#define E
#define ID(x) x
F E (1, 2)
ID(F E (3, 4))
F _Pragma("pack()") (5, 6)
ID(F _Pragma("pack()") (7, 8))
