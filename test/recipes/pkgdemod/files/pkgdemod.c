#include <stdio.h>
#include <string.h>
#include <unistd.h>
int pkgdemo_answer(void);
int main(int argc, char **argv) {
	if (argc > 1 && !strcmp(argv[1], "--once")) {
		printf("%d\n", pkgdemo_answer());
		return 0;
	}
	FILE *f = argc > 1 ? fopen(argv[1], "a") : NULL;
	if (!f) {
		perror("state");
		return 1;
	}
	fprintf(f, "started by %d\n", getuid());
	fclose(f);
	for (;;) pause();
}
