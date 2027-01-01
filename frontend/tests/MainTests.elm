module MainTests exposing (suite)

import Expect
import Json.Decode as D
import Route exposing (Route(..))
import Test exposing (Test, describe, test)
import Types
import Url


parsePath : String -> Route
parsePath path =
    Url.fromString ("https://example.com" ++ path)
        |> Maybe.map Route.fromUrl
        |> Maybe.withDefault NotFound


suite : Test
suite =
    describe "GossipGirl Frontend"
        [ routeTests
        , permissionTests
        , decoderTests
        ]


routeTests : Test
routeTests =
    describe "Route parsing and serialization"
        [ test "parses root path as Dashboard" <|
            \_ -> Expect.equal Dashboard (parsePath "/")
        , test "parses /content" <|
            \_ -> Expect.equal Content (parsePath "/content")
        , test "parses /inputs" <|
            \_ -> Expect.equal Inputs (parsePath "/inputs")
        , test "parses /issues" <|
            \_ -> Expect.equal Issues (parsePath "/issues")
        , test "parses /digests" <|
            \_ -> Expect.equal Digests (parsePath "/digests")
        , test "parses /subscribers and legacy /outputs and /people" <|
            \_ ->
                Expect.equal
                    ( Subscribers, Subscribers, Subscribers )
                    ( parsePath "/subscribers", parsePath "/outputs", parsePath "/people" )
        , test "parses /team and /account" <|
            \_ ->
                Expect.equal
                    ( Team, Account )
                    ( parsePath "/team", parsePath "/account" )
        , test "parses unknown path as NotFound" <|
            \_ -> Expect.equal NotFound (parsePath "/unknown/path")
        , test "round-trips known routes via toPath" <|
            \_ ->
                [ Dashboard, Content, Inputs, Issues, Digests, Subscribers, Team, Account ]
                    |> List.map (\r -> parsePath (Route.toPath r))
                    |> Expect.equal [ Dashboard, Content, Inputs, Issues, Digests, Subscribers, Team, Account ]
        ]


permissionTests : Test
permissionTests =
    let
        adminUser =
            Just { id = "u1", email = "admin@example.com", name = "Admin", isAdmin = True }

        editorUser =
            Just { id = "u2", email = "editor@example.com", name = "Editor", isAdmin = False }

        perms =
            { orgAdminIds = []
            , orgBillingIds = []
            , inputReadIds = [ "in-1" ]
            , outputDraftIds = [ "out-1" ]
            , outputPublishIds = [ "out-2" ]
            , subscriberManageIds = []
            }
    in
    describe "Permission helpers"
        [ test "admin can read any input and draft/publish any output" <|
            \_ ->
                Expect.equal
                    ( Types.canReadInput adminUser Types.emptyPermissions "any-in"
                    , Types.canDraftOutput adminUser Types.emptyPermissions "any-out"
                    , Types.canPublishOutput adminUser Types.emptyPermissions "any-out"
                    )
                    ( True, True, True )
        , test "unauthenticated user has no permissions" <|
            \_ ->
                Expect.equal
                    ( Types.canReadInput Nothing perms "in-1"
                    , Types.canDraftOutput Nothing perms "out-1"
                    , Types.canPublishOutput Nothing perms "out-2"
                    )
                    ( False, False, False )
        , test "editor can read only assigned inputs" <|
            \_ ->
                Expect.equal
                    ( Types.canReadInput editorUser perms "in-1"
                    , Types.canReadInput editorUser perms "in-2"
                    )
                    ( True, False )
        , test "editor with publish permission can also draft that output" <|
            \_ ->
                Expect.equal
                    { draft1 = Types.canDraftOutput editorUser perms "out-1"
                    , draft2 = Types.canDraftOutput editorUser perms "out-2"
                    , pub1 = Types.canPublishOutput editorUser perms "out-1"
                    , pub2 = Types.canPublishOutput editorUser perms "out-2"
                    }
                    { draft1 = True
                    , draft2 = True
                    , pub1 = False
                    , pub2 = True
                    }
        , test "canPublishAllOutputs requires publish on every target output for non-admins" <|
            \_ ->
                Expect.equal
                    ( Types.canPublishAllOutputs editorUser perms [ "out-2" ]
                    , Types.canPublishAllOutputs editorUser perms [ "out-1", "out-2" ]
                    , Types.canPublishAllOutputs editorUser perms []
                    )
                    ( True, False, False )
        ]


decoderTests : Test
decoderTests =
    describe "JSON decoders"
        [ test "decodes /api/bootstrap payload" <|
            \_ ->
                let
                    raw =
                        """
                        {
                          "appName": "GossipGirl",
                          "authenticated": true,
                          "devMode": true,
                          "loginUrl": "/auth/login",
                          "user": {
                            "id": "u-1",
                            "email": "editor@example.com",
                            "name": "Editor",
                            "isAdmin": false
                          },
                          "permissions": {
                            "inputReadIds": ["in-1"],
                            "outputDraftIds": ["out-1"],
                            "outputPublishIds": ["out-2"]
                          },
                          "stats": {
                            "inputs": 2,
                            "outputs": 3,
                            "subscribers": 42,
                            "issues": 5,
                            "digests": 1
                          }
                        }
                        """
                in
                case D.decodeString Types.bootstrapDecoder raw of
                    Ok bs ->
                        Expect.equal
                            { appName = bs.appName
                            , authenticated = bs.authenticated
                            , devMode = bs.devMode
                            , subscribers = bs.stats.subscribers
                            , publishIds = bs.permissions.outputPublishIds
                            }
                            { appName = "GossipGirl"
                            , authenticated = True
                            , devMode = True
                            , subscribers = 42
                            , publishIds = [ "out-2" ]
                            }

                    Err err ->
                        Expect.fail (D.errorToString err)
        , test "decodes Issue with delivery counts" <|
            \_ ->
                let
                    raw =
                        """
                        {
                          "id": "iss-1",
                          "subject": "Weekly Notes",
                          "bodyMarkdown": "# Hello",
                          "status": "sent",
                          "outputIds": ["out-1"],
                          "sentCount": 18,
                          "totalRecipients": 20,
                          "createdAt": "2026-01-01T00:00:00Z",
                          "publishedAt": "2026-01-01T01:00:00Z"
                        }
                        """
                in
                case D.decodeString Types.issueDecoder raw of
                    Ok iss ->
                        Expect.equal
                            { subject = iss.subject
                            , sentCount = iss.sentCount
                            , totalRecipients = iss.totalRecipients
                            , outputIds = iss.outputIds
                            }
                            { subject = "Weekly Notes"
                            , sentCount = 18
                            , totalRecipients = 20
                            , outputIds = [ "out-1" ]
                            }

                    Err err ->
                        Expect.fail (D.errorToString err)
        , test "decodes InputSource with nested config fields, includeSections, and status" <|
            \_ ->
                let
                    raw =
                        """
                        {
                          "id": "in-1",
                          "name": "Docs",
                          "enabled": false,
                          "lastCheckedAt": "2026-01-02T12:00:00Z",
                          "lastStatus": "ok: 12 items",
                          "config": {
                            "provider": "forgejo",
                            "apiBase": "https://git.example.com",
                            "repo": "org/docs",
                            "branch": "main",
                            "contentPaths": ["content/posts", "content/events"],
                            "includeSections": ["posts", "events"],
                            "siteBaseUrl": "https://example.com"
                          }
                        }
                        """
                in
                case D.decodeString Types.inputSourceDecoder raw of
                    Ok src ->
                        Expect.equal
                            { provider = src.provider
                            , baseUrl = src.baseUrl
                            , contentGlob = src.contentGlob
                            , includeSections = src.includeSections
                            , siteBaseUrl = src.siteBaseUrl
                            , enabled = src.enabled
                            , lastCheckedAt = src.lastCheckedAt
                            , lastStatus = src.lastStatus
                            }
                            { provider = "forgejo"
                            , baseUrl = "https://git.example.com"
                            , contentGlob = "content/posts, content/events"
                            , includeSections = "posts, events"
                            , siteBaseUrl = "https://example.com"
                            , enabled = False
                            , lastCheckedAt = Just "2026-01-02T12:00:00Z"
                            , lastStatus = Just "ok: 12 items"
                            }

                    Err err ->
                        Expect.fail (D.errorToString err)
        , test "decodes TestFetchResult for ok and error payloads" <|
            \_ ->
                let
                    rawOk =
                        """
                        {
                          "ok": true,
                          "itemCount": 25,
                          "items": [
                            { "title": "Post 1", "url": "https://example.com/1", "eventDate": "2026-01-01", "summary": "Hello", "itemKey": "posts/1.md" }
                          ],
                          "message": "ok: 25 items"
                        }
                        """

                    rawErr =
                        """
                        {
                          "ok": false,
                          "itemCount": 0,
                          "items": [],
                          "message": "Repository not found"
                        }
                        """
                in
                case ( D.decodeString (Types.testFetchResultDecoder "in-1") rawOk, D.decodeString (Types.testFetchResultDecoder "in-1") rawErr ) of
                    ( Ok okRes, Ok errRes ) ->
                        Expect.equal
                            ( { ok = okRes.ok, count = okRes.count, shown = List.length okRes.items, message = okRes.message }
                            , { ok = errRes.ok, count = errRes.count, shown = List.length errRes.items, message = errRes.message }
                            )
                            ( { ok = True, count = 25, shown = 1, message = "ok: 25 items" }
                            , { ok = False, count = 0, shown = 0, message = "Repository not found" }
                            )

                    _ ->
                        Expect.fail "Failed to decode TestFetchResult payloads"
        , test "decodes OutputChannel with fromName, replyTo, and publicSignup" <|
            \_ ->
                let
                    raw =
                        """
                        {
                          "id": "out-1",
                          "name": "Weekly News",
                          "slug": "weekly-news",
                          "description": "Weekly digest",
                          "fromName": "Editorial Team",
                          "fromEmail": "news@example.com",
                          "replyTo": "reply@example.com",
                          "doubleOptin": true,
                          "publicSignup": false
                        }
                        """
                in
                case D.decodeString Types.outputChannelDecoder raw of
                    Ok out ->
                        Expect.equal
                            { fromName = out.fromName
                            , fromEmail = out.fromEmail
                            , replyTo = out.replyTo
                            , optin = out.optin
                            , publicSignup = out.publicSignup
                            }
                            { fromName = "Editorial Team"
                            , fromEmail = "news@example.com"
                            , replyTo = Just "reply@example.com"
                            , optin = "double"
                            , publicSignup = False
                            }

                    Err err ->
                        Expect.fail (D.errorToString err)
        , test "decodes DigestRule with subjectTemplate and lastRun" <|
            \_ ->
                let
                    raw =
                        """
                        {
                          "id": "dig-1",
                          "name": "Monday Digest",
                          "inputIds": ["in-1"],
                          "outputIds": ["out-1"],
                          "windowMode": "upcoming_days",
                          "upcomingDays": 14,
                          "scheduleCron": "0 9 * * 1",
                          "useAi": true,
                          "systemPrompt": "Keep it brief",
                          "approvalMode": "draft",
                          "subjectTemplate": "{{name}} ({{count}})",
                          "enabled": true,
                          "lastRun": {
                            "status": "failed",
                            "items_found": 3,
                            "issue_id": null,
                            "error": "Upstream timeout",
                            "started_at": "2026-01-03T09:00:00Z",
                            "finished_at": "2026-01-03T09:00:05Z"
                          }
                        }
                        """
                in
                case D.decodeString Types.digestRuleDecoder raw of
                    Ok dig ->
                        Expect.equal
                            { name = dig.name
                            , filterMode = dig.filterMode
                            , upcomingDays = dig.upcomingDays
                            , aiEnabled = dig.aiEnabled
                            , subjectTemplate = dig.subjectTemplate
                            , lastRunStatus = Maybe.map .status dig.lastRun
                            , lastRunError = Maybe.andThen .error dig.lastRun
                            , lastRunItems = Maybe.map .itemsFound dig.lastRun
                            }
                            { name = "Monday Digest"
                            , filterMode = "upcoming_days"
                            , upcomingDays = 14
                            , aiEnabled = True
                            , subjectTemplate = "{{name}} ({{count}})"
                            , lastRunStatus = Just "failed"
                            , lastRunError = Just "Upstream timeout"
                            , lastRunItems = Just 3
                            }

                    Err err ->
                        Expect.fail (D.errorToString err)
        , test "decodes DigestDryRunResult with skippedEmpty, usedAi, status, and itemCount" <|
            \_ ->
                let
                    raw =
                        """
                        {
                          "skippedEmpty": true,
                          "itemCount": 0,
                          "items": [],
                          "subject": "Monday Digest",
                          "bodyMarkdown": "",
                          "usedAi": false,
                          "status": "skipped_empty"
                        }
                        """
                in
                case D.decodeString (Types.digestDryRunDecoder "dig-1") raw of
                    Ok res ->
                        Expect.equal
                            { digestId = res.digestId
                            , skippedEmpty = res.skippedEmpty
                            , itemCount = res.itemCount
                            , usedAi = res.usedAi
                            , status = res.status
                            }
                            { digestId = "dig-1"
                            , skippedEmpty = True
                            , itemCount = 0
                            , usedAi = False
                            , status = "skipped_empty"
                            }

                    Err err ->
                        Expect.fail (D.errorToString err)
        ]
