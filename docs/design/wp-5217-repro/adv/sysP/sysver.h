#ifndef SYSVER_H
#define SYSVER_H
#define SYS_OPEN(n) LIBNS_OPEN_ ## n
#define SYS_CLOSE(n) LIBNS_CLOSE_ ## n
#endif
