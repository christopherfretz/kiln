#pragma once
template <class T> struct B { virtual int f() { return 1; } virtual ~B() {} };
struct K : B<int> { virtual int key(); };
