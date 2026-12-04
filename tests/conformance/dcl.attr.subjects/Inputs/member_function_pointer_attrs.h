// A system header with the type-tag and ownership attributes on pointers
// to member function (accepted from clang 22 on).
#pragma once
struct mp_comm {};
void (mp_comm::*mp_send_m)(const void *, int, int) __attribute__((pointer_with_type_tag(mpi, 1, 3)));
typedef void (mp_comm::*mp_send_mfn)(const void *, int, int) __attribute__((pointer_with_type_tag(mpi, 1, 3)));
using mp_recv_mfn __attribute__((pointer_with_type_tag(mpi, 1, 3))) = void (mp_comm::*)(void *, int, int);
struct mp_mops {
  void (mp_comm::*send)(const void *, int, int) __attribute__((pointer_with_type_tag(mpi, 1, 3)));
};
void *(mp_comm::*mp_alloc_m)(int) __attribute__((ownership_returns(mp_mem)));
