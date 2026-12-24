// Does Linux show a thread as asleep in read(2) on a fifo although it has
// taken its byte? The end of an xtask process depends on the answer
// (spec/harness.md "Jobserver", The end of the process). The build does not
// use this file. By hand, on the file system in question:
//
//   cc -O1 -pthread -o fifo-reader-state xtask/fixtures/fifo-reader-state.c
//   mkfifo DIR/p && ./fifo-reader-state DIR/p 10000; rm DIR/p
//
// Each round, one thread blocks in read and the main thread writes a byte,
// then at once reads the reader's /proc files, as xtask does. A round counts
// when `syscall` still names the read, the fifo is empty and read has not
// returned: the byte is taken. The states printed are those of `stat` in the
// rounds that count. xtask takes `S` for a reader without a byte, and any
// other state for one that may have it.
#include <fcntl.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/syscall.h>
#include <unistd.h>

static int reader_fd;
static long rounds;
static atomic_int reader_tid;
static atomic_int returned;
static pthread_barrier_t barrier;

static void *read_bytes(void *unused) {
    (void)unused;
    atomic_store(&reader_tid, (int)syscall(SYS_gettid));
    for (long i = 0; i < rounds; i++) {
        char byte;
        pthread_barrier_wait(&barrier);
        if (read(reader_fd, &byte, 1) != 1)
            perror("read");
        atomic_store(&returned, 1);
        pthread_barrier_wait(&barrier);
    }
    return NULL;
}

// The text of /proc/self/task/<reader>/<name>.
static void proc_file(const char *name, char *text, size_t size) {
    char path[64];
    snprintf(path, sizeof path, "/proc/self/task/%d/%s", atomic_load(&reader_tid), name);
    int fd = open(path, O_RDONLY);
    ssize_t length = fd < 0 ? -1 : read(fd, text, size - 1);
    if (fd >= 0)
        close(fd);
    text[length > 0 ? length : 0] = 0;
}

static int in_the_read(void) {
    char text[256], call[32];
    proc_file("syscall", text, sizeof text);
    snprintf(call, sizeof call, "%d 0x%x ", (int)SYS_read, (unsigned)reader_fd);
    return strncmp(text, call, strlen(call)) == 0;
}

// The state follows the name, which is in parentheses.
static char state(void) {
    char text[512];
    proc_file("stat", text, sizeof text);
    const char *name_end = strrchr(text, ')');
    return name_end && name_end[1] ? name_end[2] : '?';
}

int main(int argc, char **argv) {
    if (argc != 3) {
        fprintf(stderr, "usage: %s FIFO ROUNDS\n", argv[0]);
        return 2;
    }
    rounds = atol(argv[2]);
    reader_fd = open(argv[1], O_RDWR);
    int writer_fd = open(argv[1], O_RDWR);
    if (reader_fd < 0 || writer_fd < 0) {
        perror(argv[1]);
        return 1;
    }
    pthread_barrier_init(&barrier, NULL, 2);
    pthread_t reader;
    if (pthread_create(&reader, NULL, read_bytes, NULL) != 0)
        return 1;
    while (atomic_load(&reader_tid) == 0)
        usleep(100);

    long taken = 0, states[256] = {0};
    for (long i = 0; i < rounds; i++) {
        atomic_store(&returned, 0);
        pthread_barrier_wait(&barrier);
        while (!in_the_read())
            ;
        usleep(300);
        if (write(writer_fd, "x", 1) != 1)
            perror("write");
        char now = state();
        int named = in_the_read(), left = -1;
        ioctl(reader_fd, FIONREAD, &left);
        if (named && left == 0 && !atomic_load(&returned)) {
            taken++;
            states[(unsigned char)now]++;
        }
        pthread_barrier_wait(&barrier);
    }
    pthread_join(reader, NULL);
    printf("%ld rounds, %ld with the byte taken and the read still named", rounds, taken);
    for (int c = 0; c < 256; c++)
        if (states[c])
            printf(", %ld in state %c", states[c], c);
    puts("");
    return 0;
}
