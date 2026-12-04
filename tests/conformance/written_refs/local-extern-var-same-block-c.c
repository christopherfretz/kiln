// Written references for repeated same-block `extern` variable declarations in
// C mode: every redeclaration chains to the first and gets a `redecl` row
// (WP-4390).
//@ written-refs: local-extern-var-same-block-c.refs
void h(void) {
  extern int bx;
  extern int bx;
  (void)bx;
}
int bx;

int gx;
void h2(void) {
  extern int gx;
  extern int gx;
  (void)gx;
}

void h4(void) {
  extern int mx;
  {
    extern int mx;
    extern int mx;
  }
  extern int mx;
  (void)mx;
}
int mx;

void h5(void) {
  extern int ax[];
  extern int ax[3];
  (void)ax;
}
int ax[3];
