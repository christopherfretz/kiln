void text() { asm volatile("nop\nnop"); }
int qualifier(int a) { int r; asm("nop" : "=r"(r) : "r"(a)); return r; }
int operand(int a, int b) { int r; asm volatile("nop" : "=r"(r) : "r"(b)); return r + b; }
int constraint(int a) { int r; asm volatile("nop" : "=&r"(r) : "r"(a)); return r; }
void clobber() { asm volatile("nop" : : : "cc"); }
void layout() {
  asm volatile("nop\n"
      "nop\n"
                 "nop");
}
