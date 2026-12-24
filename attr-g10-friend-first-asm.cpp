struct Q { friend void f() __asm__("lab"); };
void f() {}
