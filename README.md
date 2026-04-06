# `max-ids`

This is a quick and dirty Rust "script" to scan through all CSV files and collect statistics about discovered home, school, and work IDs. (The Python variant was too slow.) The point is to determine the maximum "within-tract sequential ID" values that occur in the synthetic population dataset. I also recorded the min and max length of the entire code itself as a sanity check. It appears the string is increased by a single digit to accommodate sequential IDs that don't fit in the reserved number of digits.

Execute with:

```bash
cargo run --release -- ../ASPR_Synthetic_Population
```

where `../ASPR_Synthetic_Population` is the path to the root of the dataset.


Output:

```
Root: /Users/rjacobson/Code/CDC/data/ASPR_Synthetic_Population
CSV files: 1987

Final maxima:
  home: seq max = 20507, field length min = 15, field length max = 16, malformed = 0
  school_public: seq max = 2789, field length min = 14, field length max = 15, malformed = 0
  school_private: seq max = 1722, field length min = 14, field length max = 14, malformed = 0
  work: seq max = 14938, field length min = 16, field length max = 16, malformed = 0
```

Table format:

| Category       | Seq Max | Field Length Min | Field Length Max |
| -------------- | ------: | ---------------: | ---------------: |
| home           |   20507 |               15 |               16 |
| school_public  |    2789 |               14 |               15 |
| school_private |    1722 |               14 |               14 |
| work           |   14938 |               16 |               16 |

---

## Data description

The following is a copy&paste of the description of how the codes are constructed. As you can see, the observed values don't match the description for the home and public school categories.

> ### 4) Aggregation
>
> a. The data from the steps above are summarized for use in CoreFlu/Bio. The final product has a single entry for each person with:
>
> 1. Age as an integer by single year
>
> 2. Home ID as a 15-character string:
>    - 11-digit tract + 4-digit within-tract sequential ID
>
> 3. School ID as a 14-character string:
>    - Public:
>      - 11-digit tract + 3-digit within-tract sequential ID
>    - Private:
>      - 5-digit county + "xprvx" + 4-digit within-county sequential ID
>
> 4. Work ID as a 16-character string:
>    - 11-digit tract + 5-digit within-tract sequential ID

## Specific concrete discrepancies 

The first 16-digit `homeId` in the file `all_states/id.csv` occurs on line 1,069,324:

```bash
sed -n '1069324p' input/id.csv
58,1600101040110000,,
```

