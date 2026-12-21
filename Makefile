.PHONY: build run run-release deploy deploy-testing test

build:
	cargo build -r

run:
	cargo run

run-release:
	cargo run -r

deploy:
	sh scripts/deploy.sh main "$${SERVICE:-pacemanbot}"

deploy-testing:
	sh scripts/deploy.sh testing "$${TEST_SERVICE:-}"

test:
	cargo test
