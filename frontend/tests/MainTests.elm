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
        , test "decodes InputSource with nested config fields" <|
            \_ ->
                let
                    raw =
                        """
                        {
                          "id": "in-1",
                          "name": "Docs",
                          "config": {
                            "provider": "forgejo",
                            "apiBase": "https://git.example.com",
                            "repo": "org/docs",
                            "branch": "main",
                            "contentPaths": ["content/posts"],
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
                            , siteBaseUrl = src.siteBaseUrl
                            }
                            { provider = "forgejo"
                            , baseUrl = "https://git.example.com"
                            , contentGlob = "content/posts"
                            , siteBaseUrl = "https://example.com"
                            }

                    Err err ->
                        Expect.fail (D.errorToString err)
        , test "decodes DigestRule" <|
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
                          "enabled": true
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
                            }
                            { name = "Monday Digest"
                            , filterMode = "upcoming_days"
                            , upcomingDays = 14
                            , aiEnabled = True
                            }

                    Err err ->
                        Expect.fail (D.errorToString err)
        ]
