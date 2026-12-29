extern "C" void f() {}
extern "C" void h() {}
extern "C" void g();
#pragma weak g = f
#pragma weak kept = f
#pragma weak changed = h
#pragma weak later = last
extern "C" void last() {}
void mangled() {}
#pragma weak lost = mangled
