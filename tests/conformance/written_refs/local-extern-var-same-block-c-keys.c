// Written references for repeated same-block `extern` variable declarations in
// C mode with substitution keys enabled: identical dump (WP-4390).
//@ written-refs: local-extern-var-same-block-c.refs
//@ args: -fkiln-written-ref-keys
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
