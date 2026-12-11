// Base classes for derivation-being-defined*.cpp: the candidate notes
// of their implicit constructors are located here, outside the tests'
// strict diagnostic lists (clang says "cannot convert argument of
// incomplete type", kiln "no known conversion").
struct Meta { int d; };
struct Meta2 { template <class T> Meta2(T &); int d; };
struct D5;
struct Meta5 { const D5 &r; };
